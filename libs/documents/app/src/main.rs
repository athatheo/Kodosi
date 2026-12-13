#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use documents::{Documents, OpenError, Viewer};
use tauri::{
    AppHandle, Manager as _, RunEvent, State, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent, Wry,
    http::{HeaderValue, header::CONTENT_SECURITY_POLICY},
    ipc::{Channel, InvokeBody, InvokeResponseBody, Request},
    menu::{Menu, MenuBuilder, MenuEvent, MenuItemBuilder, SubmenuBuilder},
    webview::{NewWindowResponse, PermissionKind, PermissionResponse},
};
use tauri_plugin_dialog::DialogExt as _;
use tauri_plugin_opener::OpenerExt as _;
use tokio::sync::mpsc;

const PAGE: &str = include_str!("page.js");
const KINDS: [&str; 4] = ["docx", "xlsx", "pptx", "pdf"];
const OPEN: &str = "open";
const OPEN_AGAIN: &str = "open-again";
const CLOSE: &str = "close";
const QUIT: &str = "quit";

struct App {
    documents: Documents,
    person: String,
    windows: Mutex<HashMap<String, Shown>>,
    next_window: AtomicU64,
}

struct Shown {
    file: PathBuf,
    page: Option<Page>,
}

struct Page {
    channel: u32,
    input: mpsc::Sender<Vec<u8>>,
}

impl Shown {
    fn attach(&mut self, channel: u32) -> mpsc::Receiver<Vec<u8>> {
        // Replace the old page before parsing. A delayed open can then only
        // finish with a closed receiver, never take over a reloaded window.
        let (input, incoming) = mpsc::channel(1);
        self.page = Some(Page { channel, input });
        incoming
    }

    fn input(&self, channel: u32) -> Option<mpsc::Sender<Vec<u8>>> {
        let page = self.page.as_ref()?;
        (page.channel == channel).then(|| page.input.clone())
    }
}

impl App {
    fn new(state_folder: PathBuf) -> Self {
        Self {
            documents: Documents::new(state_folder, documents_cli::formats()),
            person: std::env::var("USER")
                .or_else(|_| std::env::var("USERNAME"))
                .unwrap_or_else(|_| "Me".to_owned()),
            windows: Mutex::default(),
            next_window: AtomicU64::new(1),
        }
    }

    fn add(&self, file: PathBuf) -> String {
        let label = format!(
            "document-{}",
            self.next_window.fetch_add(1, Ordering::Relaxed)
        );
        self.lock()
            .insert(label.clone(), Shown { file, page: None });
        label
    }

    fn file_of(&self, label: &str) -> Option<PathBuf> {
        self.lock().get(label).map(|shown| shown.file.clone())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Shown>> {
        self.windows.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn main() -> tauri::Result<()> {
    let files: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            |app, arguments, folder| {
                let files: Vec<PathBuf> = arguments
                    .iter()
                    .skip(1)
                    .map(|file| Path::new(&folder).join(file))
                    .collect();
                drop(launched(app, &files));
            },
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .on_permission_request(|_, kind| match kind {
            PermissionKind::ClipboardRead => PermissionResponse::Default,
            _ => PermissionResponse::Deny,
        })
        .invoke_handler(tauri::generate_handler![open, send])
        .menu(menu)
        .on_menu_event(|app, event| chosen(app, &event))
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed) {
                window.state::<App>().lock().remove(window.label());
            }
        })
        .setup(move |app| {
            app.manage(App::new(app.path().app_data_dir()?.join("documents")));
            launched(app.handle(), &files)?;
            Ok(())
        });
    #[cfg(target_os = "macos")]
    let builder = builder.on_web_content_process_terminate(|webview| drop(webview.reload()));
    let app = builder.build(tauri::generate_context!())?;
    app.run(|app, event| {
        if matches!(event, RunEvent::Exit) {
            tauri::async_runtime::block_on(app.state::<App>().documents.close());
        }
    });
    Ok(())
}

fn launched(app: &AppHandle, files: &[PathBuf]) -> tauri::Result<()> {
    if files.is_empty() {
        pick(app);
    }
    for file in files {
        show(app, file)?;
    }
    Ok(())
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, keys: &str| {
        MenuItemBuilder::with_id(id, text)
            .accelerator(keys)
            .build(app)
    };
    let file = SubmenuBuilder::new(app, "File")
        .item(&item(OPEN, "Open…", "CmdOrCtrl+O")?)
        .item(&item(
            OPEN_AGAIN,
            "Open in Another Window",
            "CmdOrCtrl+Shift+N",
        )?)
        .separator()
        .item(&item(CLOSE, "Close Window", "CmdOrCtrl+W")?);
    #[cfg(target_os = "macos")]
    let menu = MenuBuilder::new(app)
        .item(
            &SubmenuBuilder::new(app, "Documents")
                .about(None)
                .separator()
                .services()
                .separator()
                .hide()
                .hide_others()
                .show_all()
                .separator()
                .quit()
                .build()?,
        )
        .item(&file.build()?)
        .item(
            &SubmenuBuilder::new(app, "Edit")
                .cut()
                .copy()
                .paste()
                .select_all()
                .build()?,
        );
    #[cfg(not(target_os = "macos"))]
    let menu = MenuBuilder::new(app).item(
        &file
            .separator()
            .item(&item(QUIT, "Quit", "CmdOrCtrl+Q")?)
            .build()?,
    );
    menu.build()
}

fn chosen(app: &AppHandle, event: &MenuEvent) {
    let focused = || {
        app.webview_windows()
            .into_values()
            .find(|window| window.is_focused().unwrap_or(false))
    };
    match event.id().as_ref() {
        OPEN => pick(app),
        OPEN_AGAIN => {
            let file = focused().and_then(|window| app.state::<App>().file_of(window.label()));
            if let Some(file) = file {
                drop(show(app, &file));
            }
        }
        CLOSE => {
            if let Some(window) = focused() {
                drop(window.close());
            }
        }
        QUIT => app.exit(0),
        _ => {}
    }
}

fn pick(app: &AppHandle) {
    let shows = app.clone();
    app.dialog()
        .file()
        .add_filter("Documents", &KINDS)
        .pick_files(move |files| {
            let files = files.unwrap_or_default();
            if files.is_empty() && shows.webview_windows().is_empty() {
                shows.exit(0);
            }
            for file in files.into_iter().filter_map(|file| file.into_path().ok()) {
                drop(show(&shows, &file));
            }
        });
}

fn show(app: &AppHandle, file: &Path) -> tauri::Result<()> {
    let file = std::path::absolute(file)?;
    let title = file.file_name().map_or_else(
        || file.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let label = app.state::<App>().add(file);
    let opener = app.clone();
    // Tauri adds the CSP only to HTML responses, so workers would otherwise run without one.
    let policy = app
        .config()
        .app
        .security
        .csp
        .as_ref()
        .and_then(|csp| HeaderValue::from_str(&csp.to_string()).ok());
    let opened = WebviewWindowBuilder::new(app, &label, WebviewUrl::default())
        .title(title)
        .inner_size(1100.0, 820.0)
        .min_inner_size(440.0, 360.0)
        .initialization_script(PAGE)
        .on_web_resource_request(move |_, response| {
            if let Some(policy) = &policy {
                response
                    .headers_mut()
                    .entry(CONTENT_SECURITY_POLICY)
                    .or_insert_with(|| policy.clone());
            }
        })
        .on_navigation(is_own)
        .on_new_window(move |url, _| {
            follow(&opener, &url);
            NewWindowResponse::Deny
        })
        .build();
    if let Err(error) = opened {
        app.state::<App>().lock().remove(&label);
        return Err(error);
    }
    Ok(())
}

fn is_own(url: &Url) -> bool {
    url.scheme() == "tauri"
        || url.host_str() == Some("tauri.localhost")
        || matches!(url.as_str(), "about:blank" | "about:srcdoc")
}

fn follow(app: &AppHandle, url: &Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        drop(app.opener().open_url(url.as_str(), None::<&str>));
    }
}

fn kind_of(file: &Path) -> Option<&'static str> {
    let extension = file.extension()?.to_str()?.to_ascii_lowercase();
    KINDS.into_iter().find(|kind| *kind == extension)
}

#[tauri::command]
async fn open(
    window: WebviewWindow,
    app: State<'_, App>,
    frames: Channel,
) -> Result<&'static str, String> {
    let label = window.label();
    let (file, kind, mut outgoing) = {
        let mut windows = app.lock();
        let shown = windows.get_mut(label).ok_or("This window has no file.")?;
        let kind = kind_of(&shown.file).ok_or_else(|| OpenError::UnknownKind.to_string())?;
        (shown.file.clone(), kind, shown.attach(frames.id()))
    };
    let viewer = Viewer {
        id: label.to_owned(),
        name: app.person.clone(),
        can_edit: true,
    };
    let mut pipe = app
        .documents
        .open(&file, viewer)
        .await
        .map_err(|error| error.to_string())?;
    if outgoing.is_closed() {
        return Err("The window closed.".to_owned());
    }
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                frame = outgoing.recv() => {
                    let Some(frame) = frame else { return };
                    if pipe.send(frame).await.is_err() {
                        return;
                    }
                }
                frame = pipe.receive() => {
                    let Some(frame) = frame else { return };
                    if frames.send(InvokeResponseBody::Raw(frame.to_vec())).is_err() {
                        return;
                    }
                }
            }
        }
    });
    Ok(kind)
}

#[tauri::command]
async fn send(
    window: WebviewWindow,
    app: State<'_, App>,
    request: Request<'_>,
) -> Result<(), String> {
    let InvokeBody::Raw(frame) = request.body() else {
        return Err("A frame comes as bytes.".to_owned());
    };
    let channel = request
        .headers()
        .get("x-document-channel")
        .and_then(|value| value.to_str().ok()?.parse().ok())
        .ok_or("The file is not open.")?;
    let input = app
        .lock()
        .get(window.label())
        .and_then(|shown| shown.input(channel))
        .ok_or("The file is not open.")?;
    input
        .send(frame.clone())
        .await
        .map_err(|_| "The document closed.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reloading_while_opening_separates_input_and_retires_the_old_page() -> Result<(), String> {
        let mut shown = Shown {
            file: "book.xlsx".into(),
            page: None,
        };
        let previous = shown.attach(1);
        let mut visible = shown.attach(2);
        assert!(previous.is_closed());
        assert!(shown.input(1).is_none());
        shown
            .input(2)
            .ok_or("missing page")?
            .try_send(vec![42])
            .map_err(|e| e.to_string())?;
        drop(shown);
        assert_eq!(visible.try_recv(), Ok(vec![42]));
        assert!(visible.is_closed());
        Ok(())
    }
}
