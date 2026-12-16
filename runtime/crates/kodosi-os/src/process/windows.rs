#![allow(unsafe_code)]

use std::{
    ffi::{OsStr, OsString, c_void},
    fs,
    os::windows::{
        ffi::OsStringExt as _,
        io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        process::CommandExt as _,
    },
    path::{Path, PathBuf},
};

use windows_sys::Win32::{
    Foundation::{
        ERROR_INVALID_PARAMETER, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
        SetHandleInformation, WAIT_TIMEOUT,
    },
    Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
    System::{
        Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
        Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
        JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
            SetInformationJobObject, TerminateJobObject,
        },
        SystemInformation::{ComputerNameDnsHostname, GetComputerNameExW},
        Threading::{
            CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS, GetCurrentProcess,
            OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
            PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, WaitForSingleObject,
        },
    },
    UI::WindowsAndMessaging::AllowSetForegroundWindow,
};

fn opened(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: transfer ownership of a successful OpenProcess to OwnedHandle.
    let process = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    };
    (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
}

pub(super) fn started(pid: u32) -> Option<u64> {
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let process = opened(pid)?;
    let (mut created, mut exited, mut kernel, mut user) = (
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
    );
    // SAFETY: all buffers are valid for their declared sizes; handles stay open during use.
    unsafe {
        if GetProcessTimes(
            process.as_raw_handle(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        ) == 0
            || WaitForSingleObject(process.as_raw_handle(), 0) != WAIT_TIMEOUT
        {
            return None;
        }
    }
    Some((u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

pub(super) fn parents() -> Option<std::collections::HashMap<u32, u32>> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut parents = std::collections::HashMap::new();
    // SAFETY: the snapshot owns its handle and row has the required struct size.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut row = PROCESSENTRY32W {
            dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).ok()?,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot.as_raw_handle(), &mut row);
        while found != 0 {
            parents.insert(row.th32ProcessID, row.th32ParentProcessID);
            found = Process32NextW(snapshot.as_raw_handle(), &mut row);
        }
    }
    Some(parents)
}

pub(super) fn executable(pid: u32) -> Option<PathBuf> {
    use windows_sys::Win32::System::Threading::QueryFullProcessImageNameW;
    let process = opened(pid)?;
    let mut length = 32768;
    let mut path = vec![0u16; 32768];
    // SAFETY: length initially covers the writable buffer, and is updated on success.
    if unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut length)
    } == 0
    {
        return None;
    }
    Some(OsString::from_wide(&path[..usize::try_from(length).ok()?]).into())
}

fn executable_extensions() -> Vec<String> {
    std::env::var("PATHEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_owned())
        .split(';')
        .filter_map(|extension| extension.strip_prefix('.'))
        .filter(|extension| !extension.is_empty())
        .map(str::to_owned)
        .collect()
}

fn present(path: &Path) -> bool {
    // App execution aliases are reparse points that only `symlink_metadata` can read.
    fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_dir())
}

pub(super) fn find_executables<'a>(
    name: &'a str,
    paths: &'a OsStr,
) -> impl Iterator<Item = PathBuf> + 'a {
    let extensions = executable_extensions();
    let named = Path::new(name).extension().is_some_and(|extension| {
        extensions
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    });
    std::env::split_paths(paths).filter_map(move |directory| {
        if named {
            let path = directory.join(name);
            return present(&path).then_some(path);
        }
        extensions
            .iter()
            .map(|extension| directory.join(format!("{name}.{extension}")))
            .find(|path| present(path))
    })
}

pub(super) fn default_shell() -> PathBuf {
    if let Some(pwsh) = super::find_executable("pwsh") {
        return pwsh;
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        let powershell =
            PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        if powershell.is_file() {
            return powershell;
        }
    }
    std::env::var_os("ComSpec").map_or_else(|| PathBuf::from("cmd.exe"), PathBuf::from)
}

pub(super) fn session_environment() -> Option<Vec<(OsString, OsString)>> {
    let mut token: HANDLE = std::ptr::null_mut();
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &raw mut token,
        )
    } == 0
    {
        return None;
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut block: *mut c_void = std::ptr::null_mut();
    if unsafe { CreateEnvironmentBlock(&raw mut block, token.as_raw_handle(), 0) } == 0 {
        return None;
    }
    let mut variables = Vec::new();
    let mut entry = block.cast::<u16>().cast_const();
    loop {
        let text = unsafe {
            let mut length = 0;
            while *entry.add(length) != 0 {
                length += 1;
            }
            std::slice::from_raw_parts(entry, length)
        };
        if text.is_empty() {
            break;
        }
        if let Some(separator) = text
            .iter()
            .skip(1)
            .position(|unit| *unit == u16::from(b'='))
        {
            let (name, value) = text.split_at(separator + 1);
            variables.push((OsString::from_wide(name), OsString::from_wide(&value[1..])));
        }
        entry = unsafe { entry.add(text.len() + 1) };
    }
    unsafe { DestroyEnvironmentBlock(block) };
    Some(variables)
}

pub(super) fn without_terminal(command: &mut std::process::Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

pub(super) struct EndRequest;

impl EndRequest {
    pub(super) const fn new() -> std::io::Result<Self> {
        Ok(Self)
    }

    pub(super) async fn received(&self) {
        std::future::pending::<()>().await;
    }
}

pub(super) fn detach(command: &mut std::process::Command) {
    command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    // A detached child that inherits these handles keeps the caller's output pipes open.
    for kind in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        let handle = unsafe { GetStdHandle(kind) };
        if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
        }
    }
}

pub(super) const fn reset_signals() {}

pub(super) fn is_running(pid: u32) -> bool {
    let Some(handle) = opened(pid) else {
        return std::io::Error::last_os_error().raw_os_error()
            != Some(ERROR_INVALID_PARAMETER.cast_signed());
    };
    unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_TIMEOUT }
}

pub(super) fn computer_name() -> Option<String> {
    let mut length = 0u32;
    unsafe {
        GetComputerNameExW(
            ComputerNameDnsHostname,
            std::ptr::null_mut(),
            &raw mut length,
        )
    };
    let mut buffer = vec![0u16; usize::try_from(length).ok()?];
    if unsafe {
        GetComputerNameExW(
            ComputerNameDnsHostname,
            buffer.as_mut_ptr(),
            &raw mut length,
        )
    } == 0
    {
        return None;
    }
    buffer.truncate(usize::try_from(length).ok()?);
    String::from_utf16(&buffer).ok()
}

pub(super) fn host_name() -> Option<String> {
    computer_name()
}

pub(super) fn allow_foreground(pid: u32) {
    unsafe { AllowSetForegroundWindow(pid) };
}

pub(super) struct Group(OwnedHandle);

impl Group {
    pub(super) fn of(pid: u32) -> std::io::Result<Self> {
        let job = closing_job()?;
        let process = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
        if process.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(job))
    }

    pub(super) fn end(&self, _force: bool) {
        unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) };
    }
}

pub(super) fn closing_job() -> std::io::Result<OwnedHandle> {
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of_val(&limits)).unwrap_or(u32::MAX),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(job)
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read as _, Write as _},
        path::Path,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };

    #[test]
    fn a_detached_program_leaves_the_callers_output_alone() {
        const NAME: &str =
            "process::windows::tests::a_detached_program_leaves_the_callers_output_alone";
        const CALLER: &str = "KODOSI_TEST_DETACHING_CALLER";
        if std::env::var_os(CALLER).is_some() {
            let system = std::env::var_os("SystemRoot").unwrap();
            let mut program = Command::new(Path::new(&system).join(r"System32\PING.EXE"));
            program
                .args(["-n", "60", "127.0.0.1"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            super::detach(&mut program);
            let id = program.spawn().unwrap().id();
            writeln!(std::io::stdout(), "\nprogram {id}").unwrap();
            return;
        }
        let mut caller = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(CALLER, "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        let mut output = String::new();
        caller
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut output)
            .unwrap();
        let open = started.elapsed();
        assert!(caller.wait().unwrap().success());
        let program = output
            .lines()
            .find_map(|line| line.strip_prefix("program ")?.trim().parse::<u32>().ok())
            .unwrap();
        let running = super::is_running(program);
        drop(
            Command::new("taskkill")
                .args(["/F", "/PID", &program.to_string()])
                .output(),
        );
        assert!(running);
        assert!(
            open < Duration::from_secs(30),
            "the output stayed open for {open:?}"
        );
    }

    #[test]
    fn the_session_environment_leaves_out_variables_of_this_program() {
        const NAME: &str =
            "process::windows::tests::the_session_environment_leaves_out_variables_of_this_program";
        const OWN: &str = "KODOSI_TEST_PROGRAM_ONLY";
        if std::env::var_os(OWN).is_none() {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", NAME, "--test-threads=1"])
                .env(OWN, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let session = super::session_environment().unwrap();
        assert!(
            session
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("SystemRoot"))
        );
        assert!(
            !session
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(OWN))
        );
    }
}
