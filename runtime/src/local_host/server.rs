use super::*;
use std::mem::DropGuard;

const ACCEPT_AGAIN: Duration = Duration::from_millis(100);

pub struct LocalServer {
    pub(super) cancel: CancellationToken,
    pub(super) task: Option<tokio::task::JoinHandle<()>>,
}
impl LocalServer {
    pub async fn shutdown(mut self) {
        self.cancel.cancel();
        if let Some(task) = self.task.take() {
            drop(task.await);
        }
    }
}
impl Drop for LocalServer {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(super) fn root_identity(root: &Path) -> String {
    crate::hex::sha256_hex(root.as_os_str().as_encoded_bytes())
}
pub(super) fn endpoint(root: &Path) -> Result<kodosi_os::ipc::Endpoint> {
    role_endpoint(root, "host")
}

pub(super) fn role_endpoint(root: &Path, role: &str) -> Result<kodosi_os::ipc::Endpoint> {
    Ok(kodosi_os::ipc::Endpoint::new(&namespace(root), role)?)
}

pub(super) fn lock_root(root: &Path) -> Result<File> {
    let file = kodosi_os::fs::open_private(&root.join("host.lock")).map_err(local_error)?;
    file.try_lock().map_err(|error| {
        Error::HostBusy(crate::text::Text::plain(format!(
            "Kodosi is already running for this data root: {error}"
        )))
    })?;
    Ok(file)
}

pub(super) async fn next_client(
    listener: &mut kodosi_os::ipc::Listener,
    failure: &mut crate::diagnostics::Repeats,
    endpoint: &str,
) -> kodosi_os::ipc::Stream {
    loop {
        match listener.accept().await {
            Ok(stream) => {
                failure.worked();
                return stream;
            }
            Err(error) => {
                if failure.new_failure(&error) {
                    tracing::warn!(%error, endpoint, "a local endpoint could not accept a client; it tries again");
                }
                tokio::time::sleep(ACCEPT_AGAIN).await;
            }
        }
    }
}

pub(super) fn local_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::InvalidInput | io::ErrorKind::PermissionDenied => {
            Error::Invalid(error.to_string())
        }
        _ => error.into(),
    }
}

pub struct HostLock {
    _file: File,
    root: PathBuf,
}

pub async fn lock_data_root(root: &Path) -> Result<HostLock> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let socket = endpoint(&root)?;
    let deadline = tokio::time::Instant::now() + LOCK_WAIT;
    loop {
        match lock_root(&root) {
            Ok(file) => return Ok(HostLock { _file: file, root }),
            Err(Error::HostBusy(message)) => {
                let live = matches!(kodosi_os::ipc::connect(&socket).await, Ok(_));
                if live || tokio::time::Instant::now() >= deadline {
                    return Err(Error::HostBusy(message));
                }
                tokio::time::sleep(LOCK_RETRY).await;
            }
            Err(error) => return Err(error),
        }
    }
}

pub async fn serve(
    runtime: RuntimeHandle,
    lock: &HostLock,
    host: HostDescription,
    clients: watch::Sender<usize>,
) -> Result<LocalServer> {
    let root = lock.root.clone();
    let mut listener = kodosi_os::ipc::Listener::bind(&endpoint(&root)?)
        .await
        .map_err(|error| {
            if error.kind() == io::ErrorKind::AddrInUse {
                Error::HostBusy(crate::text::Text::plain(
                    "another Kodosi host owns this endpoint",
                ))
            } else {
                local_error(error)
            }
        })?;
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let identity = root_identity(&root);
    let clients = std::sync::Arc::new(clients);
    let task = tokio::spawn(async move {
        let slots = std::sync::Arc::new(Semaphore::new(MAX_CONNECTIONS));
        let mut connections = JoinSet::new();
        let mut failure = crate::diagnostics::Repeats::new();
        loop {
            tokio::select! {
                biased;
                () = stop.cancelled() => break,
                stream = next_client(&mut listener, &mut failure, "host") => {
                    let Ok(permit) = std::sync::Arc::clone(&slots).try_acquire_owned() else { continue; };
                    let handle = runtime.clone(); let expected = identity.clone(); let cancel = stop.child_token();
                    let folder = root.clone();
                    clients.send_modify(|count| *count += 1);
                    let slot = DropGuard::new(std::sync::Arc::clone(&clients), |clients| {
                        clients.send_modify(|count| *count = count.saturating_sub(1));
                    });
                    connections.spawn(async move {
                        let _permit = permit;
                        let _slot = slot;
                        tokio::select! {
                            biased;
                            () = cancel.cancelled() => {},
                            result = serve_connection(stream, handle, expected, cancel.clone(), host, &folder) => {
                                if let Err(error) = result {
                                    tracing::debug!(%error, "local client disconnected");
                                }
                            }
                        }
                    });
                },
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
        stop.cancel();
        while connections.join_next().await.is_some() {}
        drop(listener);
    });
    Ok(LocalServer {
        cancel,
        task: Some(task),
    })
}

async fn serve_connection(
    mut stream: kodosi_os::ipc::Stream,
    runtime: RuntimeHandle,
    root: String,
    cancel: CancellationToken,
    host: HostDescription,
    folder: &Path,
) -> Result<()> {
    let hello: Hello =
        tokio::time::timeout(HELLO_TIMEOUT, read_json(&mut FrameReader::new(&mut stream)))
            .await
            .map_err(|_| Error::Invalid("local handshake timed out".into()))??;
    if hello.root != root {
        let refusal = Welcome {
            version: VERSION,
            error: Some("local runtime data-root mismatch".into()),
            ..Welcome::default()
        };
        return write_json(&mut stream, &refusal).await;
    }
    if hello.version != VERSION {
        let refusal = Welcome {
            version: VERSION,
            error: Some("local runtime protocol mismatch".into()),
            host: Some(host),
            terminals: local_sessions(&runtime.snapshot().await?),
            ..Welcome::default()
        };
        write_json(&mut stream, &refusal).await?;
        let request = tokio::time::timeout(
            HELLO_TIMEOUT,
            read_json::<_, ClientRequest>(&mut FrameReader::new(&mut stream)),
        )
        .await;
        if let Ok(Ok(ClientRequest::Stop { force, update })) = request {
            stop(&mut stream, &runtime, host, force, update).await?;
        }
        return Ok(());
    }
    if let Some(pipe) = hello.pipe {
        return serve_video(stream, &runtime, pipe, cancel).await;
    }
    let Some(session) = hello.session_id else {
        let pid = stream.peer_pid();
        let app = hello.client == ClientKind::App && desktop::belongs_to(folder, pid, "app").await;
        let caller = pid.and_then(kodosi_os::process::Identity::of);
        let origin = if app {
            ClientKind::App
        } else {
            ClientKind::Command
        };
        return serve_commands(
            stream,
            runtime.command_client(origin.into()),
            cancel,
            host,
            app,
            caller,
        )
        .await;
    };
    let subscription = tokio::select! {
        biased;
        () = cancel.cancelled() => return Ok(()),
        result = runtime.subscribe_terminal(session) => result,
    };
    let subscription = match subscription {
        Ok(value) => value,
        Err(error) => {
            let refusal = Welcome {
                version: VERSION,
                error: Some(error.to_string()),
                refusal: Refusal::of(&error),
                ..Welcome::default()
            };
            return write_json(&mut stream, &refusal).await;
        }
    };
    let connection = subscription.connection_id;
    let result = async {
        let welcome = Welcome {
            version: VERSION,
            terminal: Some(TerminalWelcome {
                incarnation_id: subscription.incarnation_id,
            }),
            ..Welcome::default()
        };
        write_json(&mut stream, &welcome).await?;
        serve_terminal(stream, runtime.clone(), session, subscription, cancel).await
    }
    .await;
    runtime.unsubscribe_terminal(session, connection).await;
    result
}

async fn stop<W: AsyncWrite + Unpin + Send>(
    writer: &mut W,
    runtime: &RuntimeHandle,
    host: HostDescription,
    force: bool,
    update: bool,
) -> Result<bool> {
    let open = local_sessions(&runtime.snapshot().await?);
    match stop_permission(host.kind, force, open) {
        Ok(()) => {
            write_json(writer, &json!({"kind":"stopping"})).await?;
            let stopping = runtime.clone();
            tokio::spawn(async move {
                if update {
                    stopping.shutdown_for_update().await;
                } else {
                    stopping.shutdown().await;
                }
            });
            Ok(true)
        }
        Err(message) => {
            write_json(
                writer,
                &json!({"kind":"rejected","operation":"host.stop","message":message}),
            )
            .await?;
            Ok(false)
        }
    }
}

async fn serve_commands(
    mut stream: kodosi_os::ipc::Stream,
    runtime: RuntimeHandle,
    cancel: CancellationToken,
    host: HostDescription,
    app: bool,
    caller: Option<kodosi_os::process::Identity>,
) -> Result<()> {
    let (snapshot, mut events) = runtime.observe().await?;
    let mut direct = runtime.direct().await?;
    let initial = snapshot
        .iter()
        .map(serde_json::to_value)
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let welcome = Welcome {
        version: VERSION,
        terminals: local_sessions(&snapshot),
        events: initial,
        host: Some(host),
        ..Welcome::default()
    };
    write_json(&mut stream, &welcome).await?;
    let (reader, mut writer) = stream.into_split();
    let mut reader = FrameReader::new(reader);
    reader.maximum = crate::protocol::MAX_COMMAND_BYTES;
    loop {
        tokio::select! {
            biased;
            ()=cancel.cancelled()=>return Ok(()),
            request=read_json::<_,ClientRequest>(&mut reader)=>{
                match request? {
                    ClientRequest::Command{mut command}=>{
                        let request_id=command.command.request_id().to_owned();
                        let operation=command.command.operation();
                        if !app && (command.command.desktop_owner_only() || command.command.from_recorder() || command.command.is_speech()) {
                            write_json(&mut writer,&json!({"kind":"rejected","requestId":request_id,"operation":operation,"message":"Use the Kodosi app for this action."})).await?;
                            continue;
                        }
                        if let crate::Command::CanvasDesktop { caller: peer, .. } = &mut command.command {
                            *peer = caller;
                        }
                        if let Err(error)=runtime.try_send(*command) {
                            write_json(&mut writer,&json!({"kind":"rejected","requestId":request_id,"operation":operation,"message":error.text()})).await?;
                        }
                    }
                    ClientRequest::Stop{force,update}=>{
                        if stop(&mut writer,&runtime,host,force,update).await? {
                            return Ok(());
                        }
                    }
                }
            }
            event=events.recv()=>match event {
                Ok(event) if event.reaches(runtime.consumer())=>write_event(&mut writer,&event).await?,
                Ok(_)=>{}
                Err(broadcast::error::RecvError::Lagged(skipped))=>{
                    tracing::warn!(skipped, "a client fell behind the host's events, so it starts again from a snapshot");
                    write_json(&mut writer,&json!({"kind":"resync"})).await?;
                    let (snapshot, receiver) = runtime.observe().await?;
                    events = receiver;
                    for event in snapshot { write_event(&mut writer,&event).await?; }
                }
                Err(broadcast::error::RecvError::Closed)=>return Ok(()),
            },
            event=direct.recv()=>match event {
                Some(event)=>write_event(&mut writer,&event).await?,
                None=>return Ok(()),
            },
        }
    }
}
async fn serve_video(
    mut stream: kodosi_os::ipc::Stream,
    runtime: &RuntimeHandle,
    pipe: Uuid,
    cancel: CancellationToken,
) -> Result<()> {
    let watch = match runtime.watch_video(pipe).await {
        Ok(watch) => watch,
        Err(error) => {
            let refusal = Welcome {
                version: VERSION,
                error: Some(error.to_string()),
                refusal: Refusal::of(&error),
                ..Welcome::default()
            };
            return write_json(&mut stream, &refusal).await;
        }
    };
    write_json(
        &mut stream,
        &Welcome {
            version: VERSION,
            ..Welcome::default()
        },
    )
    .await?;
    let crate::video::VideoWatch { mut shown, took } = watch;
    let (reader, mut writer) = stream.into_split();
    let mut reader = FrameReader::new(reader);
    loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(()),
            answer = read_took(&mut reader) => {
                if took.send(answer?).await.is_err() {
                    return Ok(());
                }
            }
            next = shown.recv() => match next {
                Some(next) => write_shown(&mut writer, &next).await?,
                None => return Ok(()),
            },
        }
    }
}

async fn write_event<W: AsyncWrite + Unpin + Send>(writer: &mut W, event: &Event) -> Result<()> {
    #[derive(Serialize)]
    #[serde(tag = "kind", rename = "event")]
    struct Frame<'a> {
        event: &'a Event,
    }
    write_json(writer, &Frame { event }).await
}

type Pending<T> = futures_util::stream::FuturesOrdered<futures_util::future::BoxFuture<'static, T>>;

async fn serve_terminal(
    stream: kodosi_os::ipc::Stream,
    runtime: RuntimeHandle,
    session: Uuid,
    mut subscription: terminal::Subscription,
    cancel: CancellationToken,
) -> Result<()> {
    const PENDING: usize = 32;
    let (reader, mut writer) = stream.into_split();
    let mut reader = FrameReader::new(reader);
    write_checkpoint(
        &mut writer,
        &subscription.checkpoint,
        subscription.next_sequence,
    )
    .await?;
    let incarnation = subscription.incarnation_id;
    let connection = subscription.connection_id;
    let mut admissions = Pending::<Result<()>>::new();
    let mut controls = Pending::<Result<Option<Value>>>::new();
    let mut refreshing: Option<
        futures_util::future::BoxFuture<'static, Result<crate::network::CheckpointCut>>,
    > = None;
    let mut refresh_wanted = false;
    let mut retry: Option<tokio::time::Instant> = None;
    let mut refreshes = terminal::RefreshRetry::default();
    loop {
        if refresh_wanted && refreshing.is_none() && retry.is_none() && subscription.can_refresh() {
            refresh_wanted = false;
            let handle = runtime.clone();
            refreshing = Some(Box::pin(async move {
                handle.terminal_checkpoint(session, connection).await
            }));
        }
        tokio::select! {
            biased;
            ()=cancel.cancelled()=>return Ok(()),
            result=admissions.next(),if !admissions.is_empty()=>{
                if let Some(result)=result {
                    write_frame(&mut writer,&input_ack_frame(&result)?).await?;
                }
            }
            answer=controls.next(),if !controls.is_empty()=>{
                if let Some(answer)=answer.transpose()?.flatten() {
                    write_frame(&mut writer,&control_frame(&answer)?).await?;
                }
            }
            cut=async { match refreshing.as_mut() { Some(refresh)=>refresh.await, None=>std::future::pending().await } },if refreshing.is_some()=>{
                refreshing=None;
                match cut {
                    Ok(cut)=>{
                        refreshes.worked();
                        subscription.refresh(cut);
                    }
                    Err(error)=>{
                        retry=refreshes.failed(session,&error).map(|wait|tokio::time::Instant::now()+wait);
                        refresh_wanted=retry.is_some();
                    }
                }
            }
            ()=async { tokio::time::sleep_until(retry.unwrap_or_else(tokio::time::Instant::now)).await },if retry.is_some()=>retry=None,
            frame=read_frame(&mut reader),if admissions.len()<PENDING && controls.len()<PENDING=>{
                let bytes=frame?;
                match bytes.first() {
                    Some(&INPUT)=>{
                        let handle=runtime.clone();
                        let input=Bytes::from(bytes).slice(1..);
                        admissions.push_back(Box::pin(async move {handle.write_input(session,incarnation,connection,input).await}));
                    }
                    Some(&CONTROL)=>{
                        let command:CommandEnvelope=serde_json::from_slice(&bytes[1..])?;
                        let handle=runtime.clone();
                        controls.push_back(Box::pin(async move {handle.terminal_control(command,connection).await}));
                    }
                    Some(&REFRESH) if bytes.len()==1=>refresh_wanted=true,
                    Some(&RESIZE) if bytes.len()==5=>{
                        let cols=u16::from_be_bytes([bytes[1],bytes[2]]);let rows=u16::from_be_bytes([bytes[3],bytes[4]]);
                        if let Err(error)=runtime.resize(session,incarnation,connection,cols,rows).await {
                            tracing::warn!(%session,%error,"terminal view resize was not applied");
                        }
                    }
                    _=>return Err(Error::Invalid("unsupported terminal input frame".into())),
                }
            }
            frame=subscription.recv()=>match frame? {
                Some(terminal::Frame::Data(frame))=>{
                    write_data(&mut writer, frame.sequence, &frame.bytes).await?;
                }
                Some(terminal::Frame::Control(terminal::ControlFrame::Resize{rows,cols,cell,at_sequence}))=>{
                    write_frame(&mut writer,&resize_frame(rows,cols,cell,at_sequence)?).await?;
                }
                Some(terminal::Frame::Control(terminal::ControlFrame::Snapshot{checkpoint,next_sequence}))=>{
                    retry=None;
                    refresh_wanted=false;
                    refreshes.worked();
                    write_checkpoint(&mut writer, &checkpoint, next_sequence).await?;
                }
                Some(terminal::Frame::Control(terminal::ControlFrame::Closed{reason,final_sequence}))=>{
                    write_frame(&mut writer,&control_frame(&json!({"type":"closed","reason":reason,"finalSequence":final_sequence}))?).await?;
                    return Ok(());
                }
                None=>return Ok(()),
            }
        }
    }
}
