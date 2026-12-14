use std::{
    collections::{HashMap, HashSet},
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::UnixStream,
    process::{Child, ChildStdin, ChildStdout},
    signal::unix::{SignalKind, signal},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    agent::ask_name,
    antigravity::{Antigravity, FORM, SIGN_IN, restore_failure, unanswered},
};
use crate::{identity::now_ms, text::Text};

const START: Duration = Duration::from_secs(60);
const END: Duration = Duration::from_secs(5);
const MOST_MESSAGE: usize = 8 * 1024 * 1024;
const MOST_HEAD: usize = 16 * 1024;
const MOST_BATCH: usize = 64;
const MOST_POSTED: usize = 6 * 1024 * 1024;
const MOST_PICTURE: usize = 4 * 1024 * 1024;
const MOST_WAITING: usize = 256;
const MOST_TITLE: usize = 120;
const NO_METHOD: i64 = -32601;
const PLAN_EVERY: Duration = Duration::from_secs(60);
const PLAN_TIME: Duration = Duration::from_secs(20);
const MOST_PLAN: u64 = 1024 * 1024;

pub(crate) struct Choices {
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) mode: Option<String>,
    pub(crate) resume: Option<String>,
    pub(crate) prompt: Option<String>,
}

pub(crate) async fn run(command: Vec<String>, choices: Choices) -> Result<u8, Text> {
    let (Some(socket), Some(session)) = (
        std::env::var_os(super::LINK_VARIABLE).map(PathBuf::from),
        std::env::var("KODOSI_SESSION_ID")
            .ok()
            .filter(|id| Uuid::parse_str(id).is_ok()),
    ) else {
        return Err(text!(
            "Run it in a Kodosi session, whose chat shows the agent."
        ));
    };
    let Some((agent, label)) = command.first().and_then(|program| agent_of(program)) else {
        return Err(text!(
            "Kodosi runs only the server of Antigravity CLI this way: kodosi acp -- agy acp."
        ));
    };
    let start = json!({
        "model": choices.model,
        "effort": choices.effort,
        "mode": choices.mode,
        "resume": choices.resume,
        "prompt": choices.prompt,
    });
    say(&text!(
        "{agent} runs in this session's chat. Write to it there, or here and press Return.",
        agent = label
    ));
    let mut typed = Typed::default();
    loop {
        let link = Link {
            socket: socket.clone(),
            session: session.clone(),
            id: Uuid::now_v7().to_string(),
        };
        let server = Server::start(&command).await?;
        match relay(server, link, agent, &command[0], &start, &mut typed).await? {
            Ended::Code(code) => return Ok(code),
            Ended::SignIn => {
                say(&text!(
                    "{agent} is not signed in. Sign in with its own steps below.",
                    agent = label
                ));
                report("state=blocked:kind=auth");
                if !sign_in(&command[0]).await {
                    return Err(text!("{agent} is not signed in.", agent = label));
                }
            }
        }
    }
}

fn agent_of(program: &str) -> Option<(&'static str, &'static str)> {
    let name = Path::new(program).file_name()?.to_str()?;
    (name == "agy").then_some((Antigravity::NAME, "Antigravity CLI"))
}

fn say(text: &Text) {
    write_out(&format!("{}\n", text.in_language(crate::text::language())));
}

async fn sign_in(program: &str) -> bool {
    tokio::process::Command::new(program)
        .args(["acp", "--login"])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

enum Ended {
    Code(u8),
    SignIn,
}

struct Server {
    child: Child,
    group: Option<kodosi_os::process::Group>,
    input: Option<ChildStdin>,
    output: Messages,
    started: Option<Value>,
}

impl Server {
    async fn start(command: &[String]) -> Result<Self, Text> {
        let failed = |error: io::Error| {
            text!(
                "{program} did not start: {error}",
                program = command[0].clone(),
                error = error.to_string()
            )
        };
        // The terminal's Ctrl-C cancels the turn of a server that shares its process group.
        let mut child = tokio::process::Command::new(&command[0])
            .args(&command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(failed)?;
        let group = child
            .id()
            .and_then(|pid| kodosi_os::process::Group::of(pid).ok());
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            if let Some(group) = &group {
                group.end(true);
            }
            return Err(failed(io::ErrorKind::BrokenPipe.into()));
        };
        let mut server = Self {
            child,
            group,
            input: Some(input),
            output: Messages::new(output),
            started: None,
        };
        let hello = json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": {"readTextFile": false, "writeTextFile": false},
                    "terminal": false,
                    "elicitation": {"form": {}},
                },
                "clientInfo": {"name": "kodosi", "title": "Kodosi", "version": crate::PRODUCT_VERSION},
            },
        });
        server.say(&hello).await.map_err(failed)?;
        let answer = tokio::time::timeout(START, async {
            loop {
                match server.output.next().await {
                    Some(message) if message.get("method").is_none() && message["id"] == 0 => {
                        return Some(message);
                    }
                    Some(_) => {}
                    None => return None,
                }
            }
        })
        .await
        .ok()
        .flatten();
        match answer {
            Some(answer) if answer.get("result").is_some() => {
                server.started = answer.get("result").cloned();
                Ok(server)
            }
            Some(answer) => Err(text!(
                "{program} did not start: {error}",
                program = command[0].clone(),
                error = answer
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            )),
            None => Err(failed(io::ErrorKind::TimedOut.into())),
        }
    }

    async fn say(&mut self, message: &Value) -> io::Result<()> {
        let Some(input) = self.input.as_mut() else {
            return Err(io::ErrorKind::BrokenPipe.into());
        };
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        input.write_all(&line).await?;
        input.flush().await
    }

    async fn end(mut self) -> u8 {
        drop(self.input.take());
        let status = if let Ok(status) = tokio::time::timeout(END, self.child.wait()).await {
            status.ok()
        } else {
            if let Some(group) = &self.group {
                group.end(true);
            }
            drop(self.child.start_kill());
            self.child.wait().await.ok()
        };
        if let Some(group) = &self.group {
            group.end(true);
        }
        status
            .and_then(|status| status.code())
            .and_then(|code| u8::try_from(code).ok())
            .unwrap_or(1)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(group) = &self.group {
            group.end(true);
        }
    }
}

struct Messages {
    reader: BufReader<ChildStdout>,
    line: Vec<u8>,
}

impl Messages {
    fn new(output: ChildStdout) -> Self {
        Self {
            reader: BufReader::new(output),
            line: Vec::new(),
        }
    }

    async fn next(&mut self) -> Option<Value> {
        loop {
            self.line.clear();
            let mut over = false;
            loop {
                let buffer = self.reader.fill_buf().await.ok()?;
                if buffer.is_empty() {
                    return None;
                }
                let end = buffer.iter().position(|byte| *byte == b'\n');
                let part = &buffer[..end.map_or(buffer.len(), |end| end + 1)];
                if self.line.len() + part.len() > MOST_MESSAGE {
                    over = true;
                    self.line.clear();
                } else if !over {
                    self.line.extend_from_slice(part);
                }
                let used = part.len();
                self.reader.consume(used);
                if end.is_some() {
                    break;
                }
            }
            if over {
                continue;
            }
            if let Ok(message) = serde_json::from_slice::<Value>(&self.line)
                && message.is_object()
            {
                return Some(message);
            }
        }
    }
}

struct Link {
    socket: PathBuf,
    session: String,
    id: String,
}

impl Link {
    async fn call(&self, path: &str, mut body: Value) -> io::Result<(u16, Value)> {
        body["v"] = json!(super::claude::VERSION);
        body["terminal"] = json!(self.session);
        body["link"] = json!(self.id);
        let body = serde_json::to_vec(&body)?;
        let mut stream = UnixStream::connect(&self.socket).await?;
        let head = format!(
            "POST {path} HTTP/1.1\r\nhost: kodosi\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(&body).await?;
        stream.flush().await?;
        answer(&mut stream).await
    }
}

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

async fn answer(stream: &mut UnixStream) -> io::Result<(u16, Value)> {
    let mut kept = Vec::new();
    let (head, status, length) = loop {
        let mut headers = [httparse::EMPTY_HEADER; 16];
        let mut response = httparse::Response::new(&mut headers);
        match response.parse(&kept) {
            Ok(httparse::Status::Complete(head)) => {
                let length = response
                    .headers
                    .iter()
                    .find(|header| header.name.eq_ignore_ascii_case("content-length"))
                    .and_then(|header| std::str::from_utf8(header.value).ok())
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or_default();
                if length > MOST_MESSAGE {
                    return Err(invalid("the answer is too large"));
                }
                break (head, response.code.unwrap_or_default(), length);
            }
            Ok(httparse::Status::Partial) if kept.len() <= MOST_HEAD => {
                if stream.read_buf(&mut kept).await? == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            }
            _ => return Err(invalid("the answer is not HTTP")),
        }
    };
    while kept.len() < head + length {
        if stream.read_buf(&mut kept).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    let body = &kept[head..head + length];
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(body)?
    };
    Ok((status, body))
}

#[derive(Default)]
struct Typed {
    lines: Option<mpsc::Receiver<String>>,
}

impl Typed {
    fn listen(&mut self) {
        if self.listens() {
            return;
        }
        let (sender, lines) = mpsc::channel(MOST_WAITING);
        self.lines = Some(lines);
        std::thread::spawn(move || {
            let mut input = io::stdin().lock();
            let mut kept = Vec::new();
            let mut buffer = [0u8; 4096];
            while let Ok(count) = input.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                kept.extend_from_slice(&buffer[..count]);
                while let Some(end) = kept.iter().position(|byte| *byte == b'\n') {
                    let line = String::from_utf8_lossy(&kept[..end]).trim().to_owned();
                    kept.drain(..=end);
                    if !line.is_empty() && sender.blocking_send(line).is_err() {
                        return;
                    }
                }
                if kept.len() > MOST_MESSAGE {
                    kept.clear();
                }
            }
        });
    }

    async fn next(&mut self) -> Option<String> {
        match &mut self.lines {
            Some(lines) => lines.recv().await,
            None => std::future::pending().await,
        }
    }

    const fn listens(&self) -> bool {
        self.lines.is_some()
    }
}

#[derive(Default)]
struct Open {
    calls: HashMap<u64, String>,
    prompts: Vec<u64>,
    reply: Option<Reply>,
    requests: HashSet<String>,
    forms: HashSet<String>,
    ended: Option<&'static str>,
    made: u64,
    shown: Option<&'static str>,
}

struct Reply {
    prompt: u64,
    session: String,
    notice: Option<String>,
}

impl Reply {
    fn update(&mut self, params: &Value) {
        let Some(notice) = &mut self.notice else {
            return;
        };
        let update = &params["update"];
        if params["sessionId"] != self.session || update["sessionUpdate"] != "agent_message_chunk" {
            return;
        }
        let content = &update["content"];
        if content["type"] == "text"
            && let Some(text) = content["text"].as_str()
            && notice.len() + text.len() <= 256
        {
            notice.push_str(text);
        } else {
            self.notice = None;
        }
    }

    fn quota_reached(&self) -> bool {
        const LIMIT: &str =
            "⚠ Individual quota reached. Please upgrade your subscription to increase your limits.";
        let Some(rest) = self
            .notice
            .as_deref()
            .and_then(|s| s.trim().strip_prefix(LIMIT))
        else {
            return false;
        };
        rest.is_empty()
            || rest.strip_prefix(" Resets in ").is_some_and(|time| {
                time.starts_with(|c: char| c.is_ascii_digit())
                    && time
                        .chars()
                        .all(|c| c.is_ascii_digit() || "dhms .".contains(c))
            })
    }
}

impl Open {
    fn busy(&self) -> bool {
        !self.prompts.is_empty() || !self.requests.is_empty() || !self.forms.is_empty()
    }

    fn show(&mut self) {
        let state = if !self.requests.is_empty() {
            "state=blocked:kind=permission"
        } else if !self.forms.is_empty() {
            "state=blocked:kind=question"
        } else if !self.prompts.is_empty() {
            "state=working"
        } else {
            self.ended.unwrap_or("state=idle")
        };
        if self.shown == Some(state) {
            return;
        }
        self.shown = Some(state);
        report(state);
    }
}

fn report(state: &str) {
    write_out(&format!("\x1b]7501;{state}:app=antigravity\x07"));
}

fn write_out(text: &str) {
    let mut out = io::stdout().lock();
    drop(out.write_all(text.as_bytes()));
    drop(out.flush());
}

async fn relay(
    mut server: Server,
    link: Link,
    agent: &str,
    program: &str,
    start: &Value,
    typed: &mut Typed,
) -> Result<Ended, Text> {
    let link = Arc::new(link);
    let greeting = json!({
        "k": "hello",
        "t": now_ms(),
        "agent": agent,
        "started": server.started.take(),
        "folder": std::env::current_dir().ok(),
        "start": start,
    });
    let refusal = restore_failure(&greeting);
    let followed = link
        .call("/v1/events", json!({"batch": 1, "events": [greeting]}))
        .await
        .is_ok_and(|(status, _)| status == 204);
    if !followed {
        server.end().await;
        return Err(text!("This session's chat does not take the agent."));
    }
    if let Some(error) = refusal {
        server.end().await;
        return Err(error);
    }
    let mut interrupts = signal(SignalKind::interrupt())
        .map_err(|error| Text::plain(format!("The interrupt is not taken: {error}")))?;
    let lost = CancellationToken::new();
    let (events, waiting) = mpsc::channel::<Value>(MOST_WAITING);
    let (commands_in, mut commands) = mpsc::channel::<Value>(MOST_WAITING);
    let (decided, mut decisions) = mpsc::channel::<(Value, Value)>(MOST_WAITING);
    let posting = tokio::spawn(post(Arc::clone(&link), waiting, decided, lost.clone()));
    let polling = tokio::spawn(poll(Arc::clone(&link), commands_in, lost.clone()));
    let (read_plan, requests) = mpsc::channel(1);
    let planning = tokio::spawn(read_plans(program.to_owned(), requests, events.clone()));
    let mut relay = Relay {
        server,
        events,
        open: Open::default(),
        read_plan,
    };
    relay.open.show();
    let ended = loop {
        let ended = tokio::select! {
            () = lost.cancelled() => Some(Ended::Code(0)),
            message = relay.server.output.next() => match message {
                Some(message) => relay.heard(&message, typed).await,
                None => Some(Ended::Code(0)),
            },
            command = commands.recv() => match command {
                Some(command) => relay.command(&command, typed).await,
                None => Some(Ended::Code(0)),
            },
            Some((id, decision)) = decisions.recv() => relay.decide(id, decision).await,
            written = typed.next() => match written {
                Some(words) => relay.tell(json!({"k": "typed", "t": now_ms(), "text": words})).await,
                None => Some(Ended::Code(0)),
            },
            _ = interrupts.recv() => {
                if relay.open.busy() {
                    relay.tell(json!({"k": "interrupt", "t": now_ms()})).await
                } else {
                    Some(Ended::Code(130))
                }
            }
        };
        relay.open.show();
        if let Some(ended) = ended {
            break ended;
        }
    };
    polling.abort();
    planning.abort();
    let Relay {
        server,
        events,
        mut open,
        ..
    } = relay;
    let code = server.end().await;
    if matches!(ended, Ended::Code(_)) {
        drop(events.send(json!({"k": "end", "t": now_ms()})).await);
    }
    drop(events);
    drop(tokio::time::timeout(END, posting).await);
    open.prompts.clear();
    open.requests.clear();
    open.forms.clear();
    open.ended = None;
    open.show();
    Ok(match ended {
        Ended::Code(0) => Ended::Code(code),
        ended => ended,
    })
}

struct Relay {
    server: Server,
    events: mpsc::Sender<Value>,
    open: Open,
    read_plan: mpsc::Sender<()>,
}

impl Relay {
    async fn tell(&self, event: Value) -> Option<Ended> {
        self.events
            .send(event)
            .await
            .is_err()
            .then_some(Ended::Code(1))
    }

    async fn say(&mut self, message: &Value) -> Option<Ended> {
        self.server
            .say(message)
            .await
            .is_err()
            .then_some(Ended::Code(1))
    }

    async fn heard(&mut self, message: &Value, typed: &mut Typed) -> Option<Ended> {
        let heard = hear(&mut self.open, message);
        if let Some(ask) = heard.ask.as_ref().and_then(ask_name) {
            if heard.form {
                self.open.forms.insert(ask);
            } else {
                self.open.requests.insert(ask);
            }
        }
        if let Some(id) = heard.refuse {
            let refusal = json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": NO_METHOD, "message": "Kodosi does not offer this method."},
            });
            if let Some(ended) = self.say(&refusal).await {
                return Some(ended);
            }
        }
        if heard.began {
            typed.listen();
        }
        if let Some(title) = heard.title {
            write_out(&format!("\x1b]2;{title}\x07"));
        }
        let event = heard.event?;
        let refusal = restore_failure(&event);
        let ended = self.tell(event).await;
        if let Some(error) = refusal {
            say(&error);
            return Some(Ended::Code(1));
        }
        if ended.is_none() && (heard.began || heard.ended) {
            let _ = self.read_plan.try_send(());
        }
        ended
    }

    async fn command(&mut self, command: &Value, typed: &Typed) -> Option<Ended> {
        if command["m"] == SIGN_IN {
            return Some(if typed.listens() {
                Ended::Code(1)
            } else {
                Ended::SignIn
            });
        }
        let message = call(&mut self.open, command);
        self.say(&message).await
    }

    async fn decide(&mut self, id: Value, decision: Value) -> Option<Ended> {
        if let Some(ask) = ask_name(&id) {
            self.open.requests.remove(&ask);
            self.open.forms.remove(&ask);
        }
        self.say(&json!({"jsonrpc": "2.0", "id": id, "result": decision}))
            .await
    }
}

async fn read_plans(
    program: String,
    mut requests: mpsc::Receiver<()>,
    events: mpsc::Sender<Value>,
) {
    // A short turn can finish during the opening read. Serialize reads and
    // keep one refresh pending through the cooldown, even if no more turns run.
    let mut opening = true;
    while requests.recv().await.is_some() {
        if let Some(usage) = plan_of(&program).await
            && events
                .send(json!({"k": "usage", "t": now_ms(), "usage": usage}))
                .await
                .is_err()
        {
            return;
        }
        if !opening {
            tokio::time::sleep(PLAN_EVERY).await;
        }
        opening = false;
    }
}

async fn plan_of(program: &str) -> Option<Value> {
    let mut child = tokio::process::Command::new(program)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut printed = Vec::new();
    let output = child.stdout.take()?;
    tokio::time::timeout(PLAN_TIME, output.take(MOST_PLAN).read_to_end(&mut printed))
        .await
        .ok()?
        .ok()?;
    printed
        .split(|byte| *byte == b'\n')
        .find_map(|line| serde_json::from_slice(line).ok())
}

#[derive(Default)]
struct Heard {
    event: Option<Value>,
    ask: Option<Value>,
    form: bool,
    ended: bool,
    refuse: Option<Value>,
    began: bool,
    title: Option<String>,
}

fn hear(open: &mut Open, message: &Value) -> Heard {
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    match (message.get("method"), message.get("id")) {
        (Some(method), Some(id)) => {
            if method == "session/request_permission" || method == FORM {
                Heard {
                    event: Some(
                        json!({"k": "request", "t": now_ms(), "id": id, "m": method, "p": params}),
                    ),
                    ask: Some(id.clone()),
                    form: method == FORM,
                    ..Heard::default()
                }
            } else {
                Heard {
                    refuse: Some(id.clone()),
                    ..Heard::default()
                }
            }
        }
        (Some(method), None) => {
            if method == "session/update"
                && let Some(reply) = &mut open.reply
            {
                reply.update(&params);
            }
            Heard {
                title: session_title(&params),
                event: Some(json!({"k": "note", "t": now_ms(), "m": method, "p": marked(params)})),
                ..Heard::default()
            }
        }
        (None, Some(id)) => {
            let Some(number) = id.as_u64() else {
                return Heard::default();
            };
            let Some(tag) = open.calls.remove(&number) else {
                return Heard::default();
            };
            let mut result = message.get("result").cloned();
            let ended = open
                .prompts
                .iter()
                .position(|prompt| *prompt == number)
                .is_some_and(|at| {
                    open.prompts.remove(at);
                    if let Some(reply) = open.reply.take_if(|reply| reply.prompt == number)
                        // Antigravity can end normally with only its quota notice. Normalize
                        // it here so the terminal and the chat receive the same outcome.
                        && let Some(result) = &mut result
                        && result["stopReason"] == "end_turn"
                        && reply.quota_reached()
                    {
                        result["stopReason"] = json!("quota_reached");
                    }
                    open.ended = turn_end(result.as_ref());
                    open.prompts.is_empty()
                });
            let began = tag.starts_with("session") && result.is_some();
            Heard {
                event: Some(json!({
                    "k": "reply",
                    "t": now_ms(),
                    "tag": tag,
                    "r": result,
                    "e": message.get("error"),
                })),
                began,
                ended,
                ..Heard::default()
            }
        }
        (None, None) => Heard::default(),
    }
}

fn marked(mut value: Value) -> Value {
    fn mark(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                if fields.get("type").and_then(Value::as_str) == Some("image")
                    && let Some(Value::String(data)) = fields.remove("data")
                    && data.len() <= MOST_PICTURE
                {
                    fields.insert("picture".to_owned(), Value::String(data));
                }
                fields.values_mut().for_each(mark);
            }
            Value::Array(items) => items.iter_mut().for_each(mark),
            _ => {}
        }
    }
    mark(&mut value);
    value
}

fn session_title(params: &Value) -> Option<String> {
    let update = params
        .get("update")
        .filter(|update| update["sessionUpdate"] == "session_info_update")?;
    let title = update["title"].as_str()?;
    Some(
        title
            .chars()
            .filter(|character| !character.is_control())
            .take(MOST_TITLE)
            .collect(),
    )
}

fn turn_end(result: Option<&Value>) -> Option<&'static str> {
    match result.and_then(|result| result["stopReason"].as_str()) {
        Some("end_turn") => Some("state=done"),
        Some("cancelled") => None,
        _ => Some("state=error"),
    }
}

fn call(open: &mut Open, command: &Value) -> Value {
    let mut message = json!({"jsonrpc": "2.0", "method": command["m"]});
    if !command["p"].is_null() {
        message["params"] = command["p"].clone();
    }
    if command["notify"] == true {
        return message;
    }
    open.made += 1;
    let tag = command["tag"].as_str().unwrap_or_default().to_owned();
    if command["m"] == "session/prompt" {
        open.prompts.push(open.made);
        open.reply = Some(Reply {
            prompt: open.made,
            session: command["p"]["sessionId"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            notice: Some(String::new()),
        });
        open.ended = None;
    }
    open.calls.insert(open.made, tag);
    message["id"] = json!(open.made);
    message
}

async fn post(
    link: Arc<Link>,
    mut waiting: mpsc::Receiver<Value>,
    decided: mpsc::Sender<(Value, Value)>,
    lost: CancellationToken,
) {
    let mut batch = 1u64;
    let mut held = None;
    loop {
        let first = match held.take() {
            Some(first) => first,
            None => match waiting.recv().await {
                Some(first) => first,
                None => return,
            },
        };
        let mut size = size_of(&first);
        let mut events = vec![first];
        while events.len() < MOST_BATCH {
            match waiting.try_recv() {
                Ok(event) if size + size_of(&event) > MOST_POSTED => {
                    held = Some(event);
                    break;
                }
                Ok(event) => {
                    size += size_of(&event);
                    events.push(event);
                }
                Err(_) => break,
            }
        }
        let requests = events
            .iter()
            .filter(|event| event["k"] == "request")
            .filter_map(|event| {
                let method = event["m"].as_str().unwrap_or_default();
                Some((
                    event["id"].clone(),
                    ask_name(&event["id"])?,
                    unanswered(method),
                ))
            })
            .collect::<Vec<_>>();
        batch += 1;
        let heard = link
            .call("/v1/events", json!({"batch": batch, "events": events}))
            .await;
        if !heard.is_ok_and(|(status, _)| status == 204) {
            lost.cancel();
            return;
        }
        for (id, ask, unanswered) in requests {
            tokio::spawn(wait_for_decision(
                Arc::clone(&link),
                id,
                ask,
                unanswered,
                decided.clone(),
            ));
        }
    }
}

fn size_of(event: &Value) -> usize {
    serde_json::to_vec(event).map_or(0, |bytes| bytes.len())
}

async fn poll(link: Arc<Link>, commands: mpsc::Sender<Value>, lost: CancellationToken) {
    loop {
        match link.call("/v1/next", json!({})).await {
            Ok((200, answer)) => {
                for command in answer["commands"].as_array().into_iter().flatten() {
                    if commands.send(command.clone()).await.is_err() {
                        return;
                    }
                }
            }
            Ok((204, _)) => {}
            _ => {
                lost.cancel();
                return;
            }
        }
    }
}

async fn wait_for_decision(
    link: Arc<Link>,
    id: Value,
    ask: String,
    unanswered: Value,
    decisions: mpsc::Sender<(Value, Value)>,
) {
    loop {
        match link.call("/v1/ask", json!({"ask": ask})).await {
            Ok((200, answer)) => {
                let decision = answer.get("decision").cloned().unwrap_or(unanswered);
                drop(decisions.send((id, decision)).await);
                return;
            }
            Ok((204, _)) => {}
            _ => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_notice_changes_both_the_terminal_and_chat_outcome_only_for_its_own_prompt() {
        for (session, tail, reason, status) in [
            ("reef", "", "end_turn", Some("state=error")),
            ("elsewhere", "", "end_turn", Some("state=done")),
            (
                "reef",
                "\nThis was the reported error.",
                "end_turn",
                Some("state=done"),
            ),
            ("reef", "", "cancelled", None),
        ] {
            let mut open = Open::default();
            let sent = call(
                &mut open,
                &json!({"m":"session/prompt","p":{"sessionId":"reef"},"tag":"prompt:1"}),
            );
            for text in [
                "⚠ Individual quota ",
                "reached. Please upgrade your subscription to increase your limits. Resets in 4h23m31s.",
                tail,
            ] {
                hear(
                    &mut open,
                    &json!({"method":"session/update","params":{"sessionId":session,
                        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}
                    }}),
                );
            }
            let reply = hear(
                &mut open,
                &json!({"id":sent["id"],"result":{"stopReason":reason}}),
            );
            assert_eq!(open.ended, status);
            assert_eq!(turn_end(reply.event.unwrap().get("r")), status);
        }
    }
}
