use std::{
    collections::{BTreeMap, HashMap},
    ffi::{OsStr, OsString, c_void},
    io::{self, PipeReader, PipeWriter, Read as _, Write as _},
    os::windows::{
        ffi::{OsStrExt as _, OsStringExt as _},
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr,
    sync::{Mutex, OnceLock, PoisonError, mpsc as std_mpsc},
    time::Duration,
};

use tokio::sync::{mpsc, oneshot};
use windows_sys::{
    Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation},
    Win32::{
        Foundation::{ERROR_MORE_DATA, HANDLE, LocalFree, WAIT_OBJECT_0},
        System::{
            Console::{COORD, HPCON, SetConsoleCtrlHandler},
            Diagnostics::Debug::ReadProcessMemory,
            JobObjects::{
                AssignProcessToJobObject, JOBOBJECT_BASIC_PROCESS_ID_LIST,
                JobObjectBasicProcessIdList, QueryInformationJobObject, TerminateJobObject,
            },
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
            Threading::{
                CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
                DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_BASIC_INFORMATION,
                PROCESS_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_INFORMATION,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, QueryFullProcessImageNameW,
                ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
                UpdateProcThreadAttribute, WaitForSingleObject,
            },
        },
        UI::Shell::CommandLineToArgvW,
    },
};

use super::{
    ProcessStart, ShutdownStage, Transfer, WaitOutcome, program_identity, validate_working_dir,
};
use crate::{KodosiError, Result};

const PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES: u32 = 0x08;
const READ_BYTES: usize = 64 * 1024;
const THREAD_STACK: usize = 64 * 1024;
const POLL: Duration = Duration::from_millis(20);
const MAX_JOB_PROCESSES: usize = 4096;
const OPAQUE_SHELLS: [&str; 2] = ["ssh", "wsl"];

type CreateFn = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> i32;
type ResizeFn = unsafe extern "system" fn(HPCON, COORD) -> i32;
type ReleaseFn = unsafe extern "system" fn(HPCON) -> i32;
type CloseFn = unsafe extern "system" fn(HPCON);

#[derive(Debug)]
struct Conpty {
    create: CreateFn,
    resize: ResizeFn,
    release: ReleaseFn,
    close: CloseFn,
}

fn conpty() -> Result<&'static Conpty> {
    static API: OnceLock<std::result::Result<Conpty, String>> = OnceLock::new();
    API.get_or_init(load_conpty)
        .as_ref()
        .map_err(|message| KodosiError::Spawn(message.clone()))
}

fn conpty_directory() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
        .filter(|directory| directory.join("conpty.dll").is_file());
    beside.or_else(|| {
        std::env::var_os("KODOSI_CONPTY_DIR")
            .map(PathBuf::from)
            .filter(|directory| directory.is_absolute() && directory.join("conpty.dll").is_file())
    })
}

fn load_conpty() -> std::result::Result<Conpty, String> {
    let path = conpty_directory()
        .ok_or("conpty.dll is missing; reinstall Kodosi")?
        .join("conpty.dll");
    let module = unsafe {
        LoadLibraryExW(
            wide(path.as_os_str()).as_ptr(),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return Err(format!(
            "could not load {}: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    let symbol = |name: &'static [u8]| {
        unsafe { GetProcAddress(module, name.as_ptr()) }.ok_or_else(|| {
            format!(
                "conpty.dll has no {}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            )
        })
    };
    unsafe {
        Ok(Conpty {
            create: std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateFn>(symbol(
                b"ConptyCreatePseudoConsole\0",
            )?),
            resize: std::mem::transmute::<unsafe extern "system" fn() -> isize, ResizeFn>(symbol(
                b"ConptyResizePseudoConsole\0",
            )?),
            release: std::mem::transmute::<unsafe extern "system" fn() -> isize, ReleaseFn>(
                symbol(b"ConptyReleasePseudoConsole\0")?,
            ),
            close: std::mem::transmute::<unsafe extern "system" fn() -> isize, CloseFn>(symbol(
                b"ConptyClosePseudoConsole\0",
            )?),
        })
    }
}

fn hresult(code: i32) -> io::Result<()> {
    if code >= 0 {
        return Ok(());
    }
    let code = code.cast_unsigned();
    Err(if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF).cast_signed())
    } else {
        io::Error::other(format!("ConPTY failed with 0x{code:08X}"))
    })
}

fn wide(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain(std::iter::once(0)).collect()
}

fn size(rows: u16, cols: u16) -> COORD {
    COORD {
        X: i16::try_from(cols.max(1)).unwrap_or(i16::MAX),
        Y: i16::try_from(rows.max(1)).unwrap_or(i16::MAX),
    }
}

#[derive(Debug)]
struct Console {
    api: &'static Conpty,
    handle: HPCON,
}

impl Drop for Console {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) };
    }
}

#[derive(Debug)]
struct Write {
    bytes: Vec<u8>,
    done: Option<oneshot::Sender<io::Result<usize>>>,
}

#[derive(Debug, Default)]
struct Observed {
    identities: HashMap<u32, Option<&'static str>>,
    busy: bool,
    period: u32,
}

struct Observation {
    others: Vec<u32>,
    agent: Option<(u32, &'static str)>,
    period: u32,
}

#[derive(Debug)]
pub struct KodosiPty {
    console: Option<Console>,
    job: OwnedHandle,
    process: OwnedHandle,
    child_pid: u32,
    input: std_mpsc::Sender<Write>,
    opaque: bool,
    observed: Mutex<Observed>,
}

impl KodosiPty {
    pub fn spawn_program(
        program: &Path,
        arguments: &[String],
        working_dir: Option<&str>,
        rows: u16,
        cols: u16,
        environment: &[(&str, &str)],
        _prompt_marks: Option<&Path>,
    ) -> Result<(Self, PtyReader)> {
        let api = conpty()?;
        let working_dir = validate_working_dir(working_dir)?;
        let program = resolve_program(program, working_dir)?;
        let (application, mut line) = command_line(&program, arguments)?;
        let environment = environment_block(std::env::vars_os(), environment);
        let job = kodosi_os::process::closing_job()?;
        let (input_read, input_write) = io::pipe()?;
        let (output_read, output_write) = io::pipe()?;
        let mut handle: HPCON = 0;
        hresult(unsafe {
            (api.create)(
                size(rows, cols),
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                PSEUDOCONSOLE_GLYPH_WIDTH_GRAPHEMES,
                &raw mut handle,
            )
        })?;
        let console = Console { api, handle };
        drop((input_read, output_write));
        let (process, child_pid) = start(
            &console,
            &job,
            &application,
            &mut line,
            &environment,
            working_dir,
        )?;
        // Our reference would keep the output pipe open after the last process exits.
        drop(hresult(unsafe { (api.release)(console.handle) }));
        let (input, requests) = std_mpsc::channel();
        spawn_writer(input_write, requests)?;
        let output = spawn_reader(output_read)?;
        let opaque = program
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                OPAQUE_SHELLS
                    .iter()
                    .any(|shell| shell.eq_ignore_ascii_case(stem))
            })
            || is_system_bash(&program);
        Ok((
            Self {
                console: Some(console),
                job,
                process,
                child_pid,
                input: input.clone(),
                opaque,
                observed: Mutex::new(Observed::default()),
            },
            PtyReader {
                output,
                chunk: Vec::new(),
                offset: 0,
                input,
                in_flight: None,
            },
        ))
    }

    pub const fn working_directory(&self) -> Option<PathBuf> {
        None
    }

    pub fn foreground_process_group(&self) -> Option<u32> {
        if self.opaque {
            return Some(self.child_pid);
        }
        let observation = self.observe();
        if observation.others.is_empty() {
            return Some(self.child_pid);
        }
        Some(
            observation
                .agent
                .map_or(u32::MAX - observation.period, |(pid, _)| pid),
        )
    }

    pub fn foreground_is_child(&self) -> bool {
        !self.opaque && self.observe().others.is_empty()
    }

    pub const fn reads_keys(&self) -> bool {
        false
    }

    pub fn foreground_program(&self) -> Option<String> {
        if self.opaque {
            return None;
        }
        self.observe().agent.map(|(_, name)| name.to_owned())
    }

    pub const fn foreground_variable(&self, _name: &str) -> Option<String> {
        None
    }

    pub const fn foreground_arguments(&self) -> Vec<String> {
        Vec::new()
    }

    pub fn resize(
        &self,
        rows: u16,
        cols: u16,
        _width_pixels: Option<u16>,
        _height_pixels: Option<u16>,
    ) -> Result<()> {
        self.console.as_ref().map_or(Ok(()), |console| {
            Ok(hresult(unsafe {
                (console.api.resize)(console.handle, size(rows, cols))
            })?)
        })
    }

    pub fn request_shutdown(&mut self, stage: ShutdownStage) -> Result<()> {
        match stage {
            ShutdownStage::Interrupt => {
                drop(self.input.send(Write {
                    bytes: vec![0x03],
                    done: None,
                }));
            }
            ShutdownStage::Hangup => drop(self.console.take()),
            ShutdownStage::Terminate | ShutdownStage::Force => {
                if unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } == 0 {
                    return Err(io::Error::last_os_error().into());
                }
            }
        }
        Ok(())
    }

    async fn wait(&self) {
        while !self.exited() {
            tokio::time::sleep(POLL).await;
        }
    }

    pub async fn wait_within(&mut self, grace: Duration) -> Result<WaitOutcome> {
        Ok(tokio::time::timeout(grace, async {
            self.wait().await;
            while !self.job_processes().is_empty() {
                tokio::time::sleep(POLL).await;
            }
        })
        .await
        .map_or(WaitOutcome::TimedOut, |()| WaitOutcome::Reaped))
    }

    fn exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }

    fn job_processes(&self) -> Vec<u32> {
        let header = std::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
            / size_of::<usize>();
        let mut capacity = 32;
        loop {
            let mut buffer = vec![0usize; header + capacity];
            let bytes = u32::try_from(size_of_val(buffer.as_slice())).unwrap_or(u32::MAX);
            let succeeded = unsafe {
                QueryInformationJobObject(
                    self.job.as_raw_handle(),
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    bytes,
                    ptr::null_mut(),
                )
            } != 0;
            let more = !succeeded
                && io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA.cast_signed());
            if !succeeded && !more {
                return Vec::new();
            }
            let list = unsafe { &*buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>() };
            let assigned = list.NumberOfAssignedProcesses as usize;
            let listed = (list.NumberOfProcessIdsInList as usize).min(capacity);
            if (more || assigned > listed) && capacity < MAX_JOB_PROCESSES {
                capacity = (capacity * 2).min(MAX_JOB_PROCESSES);
                continue;
            }
            return buffer[header..header + listed]
                .iter()
                .filter_map(|pid| u32::try_from(*pid).ok())
                .collect();
        }
    }

    fn observe(&self) -> Observation {
        let processes = self.job_processes();
        let others: Vec<u32> = processes
            .iter()
            .copied()
            .filter(|pid| *pid != self.child_pid)
            .collect();
        let mut observed = self.observed.lock().unwrap_or_else(PoisonError::into_inner);
        observed.identities.retain(|pid, _| processes.contains(pid));
        let root = processes
            .contains(&self.child_pid)
            .then_some(self.child_pid);
        let mut agent = None;
        for pid in root.into_iter().chain(others.iter().copied()) {
            let identity = *observed
                .identities
                .entry(pid)
                .or_insert_with(|| image_identity(pid));
            if agent.is_none() {
                agent = identity.map(|name| (pid, name));
            }
        }
        let busy = !others.is_empty();
        if busy && !observed.busy {
            observed.period = observed.period.wrapping_add(1);
        }
        observed.busy = busy;
        Observation {
            others,
            agent,
            period: observed.period,
        }
    }
}

impl Drop for KodosiPty {
    fn drop(&mut self) {
        unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) };
    }
}

#[derive(Debug)]
pub struct PtyReader {
    output: mpsc::Receiver<io::Result<Vec<u8>>>,
    chunk: Vec<u8>,
    offset: usize,
    input: std_mpsc::Sender<Write>,
    in_flight: Option<oneshot::Receiver<io::Result<usize>>>,
}

enum Event {
    Output(Option<io::Result<Vec<u8>>>),
    Written(std::result::Result<io::Result<usize>, oneshot::error::RecvError>),
}

impl PtyReader {
    pub const fn write_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.offset < self.chunk.len() {
            return Ok(self.copy(buf));
        }
        let chunk = self.output.recv().await;
        self.receive(chunk, buf)
    }

    pub async fn transfer(
        &mut self,
        read: &mut [u8],
        write: Option<&[u8]>,
    ) -> io::Result<Transfer> {
        if self.in_flight.is_none()
            && let Some(bytes) = write.filter(|bytes| !bytes.is_empty())
        {
            let (done, completion) = oneshot::channel();
            if self
                .input
                .send(Write {
                    bytes: bytes.to_vec(),
                    done: Some(done),
                })
                .is_ok()
            {
                self.in_flight = Some(completion);
            }
        }
        if self.offset < self.chunk.len() {
            return Ok(Transfer::Read(self.copy(read)));
        }
        let event = {
            let output = &mut self.output;
            let in_flight = &mut self.in_flight;
            tokio::select! {
                biased;
                written = async {
                    match in_flight.as_mut() {
                        Some(completion) => completion.await,
                        None => std::future::pending().await,
                    }
                }, if in_flight.is_some() => Event::Written(written),
                chunk = output.recv() => Event::Output(chunk),
            }
        };
        match event {
            Event::Written(written) => {
                self.in_flight = None;
                match written {
                    Ok(Ok(count)) => Ok(Transfer::Wrote(count)),
                    Ok(Err(_)) | Err(_) => Ok(Transfer::Read(0)),
                }
            }
            Event::Output(chunk) => self.receive(chunk, read).map(Transfer::Read),
        }
    }

    fn receive(&mut self, chunk: Option<io::Result<Vec<u8>>>, buf: &mut [u8]) -> io::Result<usize> {
        match chunk {
            Some(Ok(chunk)) => {
                self.chunk = chunk;
                self.offset = 0;
                Ok(self.copy(buf))
            }
            Some(Err(error)) => Err(error),
            None => Ok(0),
        }
    }

    fn copy(&mut self, buf: &mut [u8]) -> usize {
        let count = buf.len().min(self.chunk.len() - self.offset);
        buf[..count].copy_from_slice(&self.chunk[self.offset..self.offset + count]);
        self.offset += count;
        count
    }
}

struct AttributeList(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for AttributeList {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

fn start(
    console: &Console,
    job: &OwnedHandle,
    application: &Path,
    line: &mut [u16],
    environment: &[u16],
    directory: Option<&Path>,
) -> Result<(OwnedHandle, u32)> {
    let mut bytes = 0;
    unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &raw mut bytes) };
    let mut storage = vec![0u64; bytes.div_ceil(8)];
    let list: LPPROC_THREAD_ATTRIBUTE_LIST = storage.as_mut_ptr().cast();
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &raw mut bytes) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let list = AttributeList(list);
    if unsafe {
        UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console.handle as *const c_void,
            size_of::<HPCON>(),
            ptr::null_mut(),
            ptr::null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of::<STARTUPINFOEXW>()).unwrap_or(u32::MAX);
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.lpAttributeList = list.0;
    let mut information = PROCESS_INFORMATION::default();
    let application = wide(application.as_os_str());
    let directory = directory.map(|directory| wide(directory.as_os_str()));
    // A host started in a new process group ignores Ctrl+C, and children inherit that.
    unsafe { SetConsoleCtrlHandler(None, 0) };
    // Windows refuses to create a packaged app directly in a job while another instance runs.
    if unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
            environment.as_ptr().cast(),
            directory.as_ref().map_or(ptr::null(), Vec::as_ptr),
            &raw const startup.StartupInfo,
            &raw mut information,
        )
    } == 0
    {
        return Err(KodosiError::Spawn(format!(
            "could not start the program: {}",
            io::Error::last_os_error()
        )));
    }
    let (process, thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(information.hProcess),
            OwnedHandle::from_raw_handle(information.hThread),
        )
    };
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0
        || unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX
    {
        let error = io::Error::last_os_error();
        unsafe { TerminateProcess(process.as_raw_handle(), 1) };
        return Err(KodosiError::Spawn(format!(
            "could not start the program: {error}"
        )));
    }
    drop(thread);
    Ok((process, information.dwProcessId))
}

fn spawn_writer(mut pipe: PipeWriter, requests: std_mpsc::Receiver<Write>) -> io::Result<()> {
    std::thread::Builder::new()
        .name("kodosi-pty-input".to_owned())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            for request in requests {
                let result = pipe.write_all(&request.bytes).map(|()| request.bytes.len());
                let failed = result.is_err();
                if let Some(done) = request.done {
                    drop(done.send(result));
                }
                if failed {
                    break;
                }
            }
        })?;
    Ok(())
}

fn spawn_reader(mut pipe: PipeReader) -> io::Result<mpsc::Receiver<io::Result<Vec<u8>>>> {
    let (sender, receiver) = mpsc::channel(8);
    std::thread::Builder::new()
        .name("kodosi-pty-output".to_owned())
        .stack_size(THREAD_STACK)
        .spawn(move || {
            let mut buffer = vec![0u8; READ_BYTES];
            loop {
                let item = pipe.read(&mut buffer).map(|count| buffer[..count].to_vec());
                let last = !matches!(&item, Ok(bytes) if !bytes.is_empty());
                if sender.blocking_send(item).is_err() || last {
                    break;
                }
            }
        })?;
    Ok(receiver)
}

fn resolve_program(program: &Path, working_dir: Option<&Path>) -> Result<PathBuf> {
    let candidate = if program.is_absolute() {
        program.to_owned()
    } else if program.components().count() > 1 {
        working_dir.map_or_else(|| program.to_owned(), |directory| directory.join(program))
    } else {
        program
            .to_str()
            .and_then(kodosi_os::process::find_executable)
            .unwrap_or_default()
    };
    // App execution aliases are reparse points that only `symlink_metadata` can read.
    if std::fs::symlink_metadata(&candidate).is_ok_and(|metadata| !metadata.is_dir()) {
        Ok(candidate)
    } else {
        Err(KodosiError::Spawn(format!(
            "command not found: {}",
            program.display()
        )))
    }
}

fn is_system_bash(program: &Path) -> bool {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    program
        .file_stem()
        .is_some_and(|stem| stem.eq_ignore_ascii_case("bash"))
        && program.parent().is_some_and(|parent| {
            parent
                .as_os_str()
                .eq_ignore_ascii_case(Path::new(&root).join("System32"))
        })
}

fn is_batch(program: &Path) -> bool {
    program.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
    })
}

fn command_line(program: &Path, arguments: &[String]) -> Result<(PathBuf, Vec<u16>)> {
    let mut line = Vec::new();
    if !is_batch(program) {
        push_argument(&mut line, program.as_os_str());
        for argument in arguments {
            line.push(u16::from(b' '));
            push_argument(&mut line, OsStr::new(argument));
        }
        line.push(0);
        return Ok((program.to_owned(), line));
    }
    let script = program
        .to_str()
        .filter(|script| safe_for_cmd(script) && !script.contains('"'));
    let Some(script) = script else {
        return Err(KodosiError::Spawn(format!(
            "the script path cannot run safely through cmd.exe: {}",
            program.display()
        )));
    };
    if let Some(argument) = arguments.iter().find(|argument| !safe_for_cmd(argument)) {
        return Err(KodosiError::Spawn(format!(
            "the argument cannot pass safely through cmd.exe: {argument}"
        )));
    }
    let shell = std::env::var_os("ComSpec").map_or_else(
        || {
            std::env::var_os("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
                .join(r"System32\cmd.exe")
        },
        PathBuf::from,
    );
    let mut command = format!("\"{script}\"");
    for argument in arguments {
        if argument.contains(' ') {
            command.push_str(" \"");
            command.push_str(argument);
            command.push('"');
        } else {
            command.push(' ');
            command.push_str(argument);
        }
    }
    push_argument(&mut line, shell.as_os_str());
    line.extend(format!(" /d /s /c \"{command}\"").encode_utf16());
    line.push(0);
    Ok((shell, line))
}

fn safe_for_cmd(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|character| {
            character.is_alphanumeric() || " _-=.:/\\@+,#~[]{}$'".contains(character)
        })
}

fn push_argument(line: &mut Vec<u16>, argument: &OsStr) {
    let units: Vec<u16> = argument.encode_wide().collect();
    let space = u16::from(b' ');
    let tab = u16::from(b'\t');
    let quote = u16::from(b'"');
    let backslash = u16::from(b'\\');
    if !units.is_empty() && !units.iter().any(|unit| [space, tab, quote].contains(unit)) {
        line.extend(units);
        return;
    }
    line.push(quote);
    let mut backslashes = 0;
    for unit in units {
        if unit == backslash {
            backslashes += 1;
        } else {
            if unit == quote {
                line.extend(std::iter::repeat_n(backslash, backslashes + 1));
            }
            backslashes = 0;
        }
        line.push(unit);
    }
    line.extend(std::iter::repeat_n(backslash, backslashes));
    line.push(quote);
}

// Windows requires environment blocks to be sorted case-insensitively by name.
fn environment_block(
    inherited: impl IntoIterator<Item = (OsString, OsString)>,
    overrides: &[(&str, &str)],
) -> Vec<u16> {
    let mut variables: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    for (key, value) in inherited {
        let name = key.to_string_lossy().to_uppercase();
        if !name.is_empty() && name != "TERMINFO" {
            variables.insert(name, (key, value));
        }
    }
    for (key, value) in [
        ("TERM", "xterm-256color"),
        ("COLORTERM", "truecolor"),
        ("TERM_PROGRAM", crate::TERMINAL_PROGRAM),
        ("TERM_PROGRAM_VERSION", crate::GHOSTTY_VERSION),
    ]
    .into_iter()
    .chain(overrides.iter().copied())
    {
        variables.insert(key.to_uppercase(), (key.into(), value.into()));
    }
    let mut block = Vec::new();
    for (key, value) in variables.values() {
        block.extend(key.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    if block.len() == 1 {
        block.push(0);
    }
    block
}

fn image_identity(pid: u32) -> Option<&'static str> {
    let process = open_process(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let path = image_path(&process)?;
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    program_identity(&[stem])
}

fn open_process(pid: u32, access: u32) -> Option<OwnedHandle> {
    let handle = unsafe { OpenProcess(access, 0, pid) };
    (!handle.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn image_path(process: &OwnedHandle) -> Option<PathBuf> {
    let mut buffer = [0u16; 1024];
    let mut length = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
    if unsafe {
        QueryFullProcessImageNameW(
            process.as_raw_handle(),
            PROCESS_NAME_WIN32,
            buffer.as_mut_ptr(),
            &raw mut length,
        )
    } == 0
    {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(
        buffer.get(..usize::try_from(length).ok()?)?,
    )))
}

const PARAMETERS: usize = 0x20;
const FOLDER: usize = 0x38;
const COMMAND_LINE: usize = 0x70;
const VARIABLES: usize = 0x80;
const VARIABLES_SIZE: usize = 0x3F0;
const MOST_VARIABLES: usize = 4 * 1024 * 1024;

pub fn process_start(pid: u32) -> Option<ProcessStart> {
    let process = open_process(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
    let program = image_path(&process)?;
    let mut basic = PROCESS_BASIC_INFORMATION::default();
    let mut returned = 0;
    let status = unsafe {
        NtQueryInformationProcess(
            process.as_raw_handle(),
            ProcessBasicInformation,
            (&raw mut basic).cast(),
            u32::try_from(size_of_val(&basic)).ok()?,
            &raw mut returned,
        )
    };
    if status < 0 {
        return None;
    }
    let memory = Memory(process);
    let parameters = word(
        &memory.read(basic.PebBaseAddress.addr() + PARAMETERS, 8)?,
        0,
    )?;
    let header = memory.read(parameters, VARIABLES_SIZE + 8)?;
    let variables = memory.read_some(
        word(&header, VARIABLES)?,
        word(&header, VARIABLES_SIZE)?.min(MOST_VARIABLES),
    )?;
    Some(ProcessStart {
        program,
        arguments: split_command_line(&memory.text(&header, COMMAND_LINE)?)?,
        variables: variable_pairs(&variables),
        directory: PathBuf::from(OsString::from_wide(&memory.text(&header, FOLDER)?)),
    })
}

struct Memory(OwnedHandle);

impl Memory {
    fn read(&self, address: usize, length: usize) -> Option<Vec<u8>> {
        self.read_some(address, length)
            .filter(|bytes| bytes.len() == length)
    }

    // `ReadProcessMemory` fails on a partial read across unmapped pages but still sets `read`.
    fn read_some(&self, address: usize, length: usize) -> Option<Vec<u8>> {
        let mut bytes = vec![0; length];
        let mut read = 0;
        unsafe {
            ReadProcessMemory(
                self.0.as_raw_handle(),
                ptr::without_provenance(address),
                bytes.as_mut_ptr().cast(),
                length,
                &raw mut read,
            )
        };
        bytes.truncate(read);
        (read > 0).then_some(bytes)
    }

    fn text(&self, header: &[u8], place: usize) -> Option<Vec<u16>> {
        let length = usize::from(u16::from_ne_bytes(
            header.get(place..place + 2)?.try_into().ok()?,
        ));
        if length == 0 {
            return Some(Vec::new());
        }
        Some(wide_units(&self.read(word(header, place + 8)?, length)?))
            .filter(|text| !text.contains(&0))
    }
}

fn word(bytes: &[u8], place: usize) -> Option<usize> {
    Some(usize::from_ne_bytes(
        bytes.get(place..place + 8)?.try_into().ok()?,
    ))
}

fn wide_units(bytes: &[u8]) -> Vec<u16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_ne_bytes(*pair))
        .collect()
}

fn split_command_line(line: &[u16]) -> Option<Vec<String>> {
    if line.is_empty() {
        return Some(Vec::new());
    }
    let line: Vec<u16> = line.iter().copied().chain(std::iter::once(0)).collect();
    let mut count = 0;
    let list = unsafe { CommandLineToArgvW(line.as_ptr(), &raw mut count) };
    if list.is_null() {
        return None;
    }
    let arguments = (0..usize::try_from(count).ok()?)
        .map(|index| {
            let argument = unsafe { *list.add(index) };
            let mut length = 0;
            while unsafe { *argument.add(length) } != 0 {
                length += 1;
            }
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(argument, length) })
        })
        .collect();
    unsafe { LocalFree(list.cast()) };
    Some(arguments)
}

fn variable_pairs(block: &[u8]) -> Vec<(String, String)> {
    wide_units(block)
        .split(|unit| *unit == 0)
        .take_while(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let entry = String::from_utf16_lossy(entry);
            let (name, value) = entry.split_once('=')?;
            (!name.is_empty()).then(|| (name.to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(line: &[u16]) -> String {
        String::from_utf16_lossy(&line[..line.len() - 1])
    }

    #[test]
    fn arguments_are_quoted_as_windows_reads_them() {
        let mut line = Vec::new();
        for (argument, expected) in [
            ("plain", "plain"),
            ("two words", "\"two words\""),
            ("", "\"\""),
            (r#"say "hi""#, r#""say \"hi\"""#),
            (r"C:\path with space\", r#""C:\path with space\\""#),
        ] {
            line.clear();
            push_argument(&mut line, OsStr::new(argument));
            assert_eq!(String::from_utf16_lossy(&line), expected);
        }
    }

    #[test]
    fn batch_launchers_run_through_cmd_with_safe_arguments_only() {
        let (application, line) = command_line(
            Path::new(r"C:\npm\claude.cmd"),
            &["--resume".into(), "abc-1".into()],
        )
        .unwrap();
        assert!(
            application
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("cmd.exe")
        );
        assert!(arguments(&line).ends_with(r#" /d /s /c ""C:\npm\claude.cmd" --resume abc-1""#));
        for unsafe_argument in ["a&b", "%PATH%", "a|b", "a\"b", "!x!", "a^b", "a<b", ""] {
            assert!(
                command_line(Path::new(r"C:\npm\claude.cmd"), &[unsafe_argument.into()]).is_err()
            );
        }
        let (application, line) =
            command_line(Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe"), &[]).unwrap();
        assert_eq!(
            application,
            Path::new(r"C:\Program Files\PowerShell\7\pwsh.exe")
        );
        assert_eq!(
            arguments(&line),
            r#""C:\Program Files\PowerShell\7\pwsh.exe""#
        );
    }

    #[test]
    fn bare_names_come_from_path_and_never_from_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let shadow = folder.path().join("cmd.exe");
        std::fs::write(&shadow, b"").unwrap();
        let resolved = resolve_program(Path::new("cmd"), Some(folder.path())).unwrap();
        assert_ne!(resolved, shadow);
        assert!(
            resolved
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
        );
        assert!(resolve_program(Path::new("kodosi-missing-program"), None).is_err());
    }

    #[test]
    fn a_terminal_started_as_an_agent_reports_that_agent() {
        let folder = tempfile::tempdir().unwrap();
        let agent = folder.path().join("codex.exe");
        let system = std::env::var_os("SystemRoot").unwrap();
        std::fs::copy(Path::new(&system).join(r"System32\cmd.exe"), &agent).unwrap();
        let (pty, _reader) =
            KodosiPty::spawn_program(&agent, &["/d".into(), "/k".into()], None, 24, 80, &[], None)
                .unwrap();
        assert_eq!(pty.foreground_program().as_deref(), Some("codex"));
    }

    #[test]
    fn another_program_reads_as_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let system = std::env::var_os("SystemRoot").unwrap();
        let mut program = std::process::Command::new(Path::new(&system).join(r"System32\cmd.exe"))
            .args(["/d", "/k", "rem", "two words"])
            .env("KODOSI_START", "a b=c")
            .current_dir(folder.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let begun = std::time::Instant::now();
        let start = loop {
            if let Some(start) = process_start(program.id()) {
                break Some(start);
            }
            if begun.elapsed() > Duration::from_secs(5) {
                break None;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        program.kill().unwrap();
        program.wait().unwrap();

        let start = start.unwrap();
        assert!(
            start
                .program
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
        );
        assert_eq!(start.arguments[1..], ["/d", "/k", "rem", "two words"]);
        assert!(
            start
                .variables
                .contains(&("KODOSI_START".to_owned(), "a b=c".to_owned()))
        );
        assert_eq!(
            kodosi_os::fs::canonicalize(&start.directory).unwrap(),
            kodosi_os::fs::canonicalize(folder.path()).unwrap()
        );
    }

    #[tokio::test]
    async fn a_program_runs_inside_its_terminals_job() {
        let system = std::env::var_os("SystemRoot").unwrap();
        let cmd = Path::new(&system).join(r"System32\cmd.exe");
        let (shell, _output) =
            KodosiPty::spawn_program(&cmd, &["/d".into(), "/k".into()], None, 24, 80, &[], None)
                .unwrap();
        assert!(shell.job_processes().contains(&shell.child_pid));
        let arguments = ["/d", "/c", "exit", "7"].map(str::to_owned);
        let (program, _output) =
            KodosiPty::spawn_program(&cmd, &arguments, None, 24, 80, &[], None).unwrap();
        tokio::time::timeout(Duration::from_secs(10), program.wait())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn interrupt_reaches_a_program_of_a_host_that_ignores_ctrl_c() {
        const NAME: &str =
            "pty::windows::tests::interrupt_reaches_a_program_of_a_host_that_ignores_ctrl_c";
        const HOST: &str = "KODOSI_TEST_HOST_IGNORES_CTRL_C";
        if std::env::var_os(HOST).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--test-threads=1"])
                .env(HOST, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        }
        unsafe { SetConsoleCtrlHandler(None, 1) };
        let system = std::env::var_os("SystemRoot").unwrap();
        let ping = Path::new(&system).join(r"System32\PING.EXE");
        let arguments = ["-t", "127.0.0.1"].map(str::to_owned);
        let (mut program, _output) =
            KodosiPty::spawn_program(&ping, &arguments, None, 24, 80, &[], None).unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        program.request_shutdown(ShutdownStage::Interrupt).unwrap();
        let exited = tokio::time::timeout(Duration::from_secs(10), program.wait()).await;
        assert!(exited.is_ok(), "the program ignored Ctrl+C");
    }

    #[test]
    fn environment_passes_the_hosts_variables_and_describes_the_terminal() {
        let inherited = [
            ("WT_SESSION", "1"),
            ("TERMINFO", r"C:\terminfo"),
            ("Term", "dumb"),
            ("Path", r"C:\bin"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let block = environment_block(inherited, &[("KODOSI_SESSION_ID", "id")]);
        let text = String::from_utf16_lossy(&block);
        let variables: Vec<&str> = text.split('\0').filter(|entry| !entry.is_empty()).collect();
        let version = format!("TERM_PROGRAM_VERSION={}", crate::GHOSTTY_VERSION);
        assert_eq!(
            variables,
            [
                "COLORTERM=truecolor",
                "KODOSI_SESSION_ID=id",
                r"Path=C:\bin",
                "TERM=xterm-256color",
                "TERM_PROGRAM=ghostty",
                version.as_str(),
                "WT_SESSION=1",
            ]
        );
        assert!(block.ends_with(&[0, 0]));
    }
}
