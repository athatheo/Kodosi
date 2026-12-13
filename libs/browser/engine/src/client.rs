use std::{os::raw::c_int, rc::Rc};

use cef::*;
use shared_browser::{Dialog, DialogKind};
use stream_encode::Picture;

use crate::{
    cursor,
    engine::{self, Origin, Painting, Shared},
    filters, renderer,
};
#[cfg(target_os = "macos")]
use objc2_io_surface::IOSurfaceRef;

const SCREEN_WIDTH: u32 = 1920;
const SCREEN_HEIGHT: u32 = 1080;
const MENU_BAR: c_int = 25;
const ICON_PIXELS: u32 = 32;

#[cfg(target_os = "macos")]
type CursorHandle = *mut u8;

pub(crate) fn new(origin: Origin, shared: Rc<Shared>) -> Client {
    let blocker = matches!(origin, Origin::Tab { .. }).then(filters::blocker);
    ClientBuilder::new(
        matches!(origin, Origin::Tab { .. }).then(|| shared.sound.handler()),
        RenderHandlerBuilder::new(shared),
        LifeSpanHandlerBuilder::new(origin),
        DisplayHandlerBuilder::new(),
        LoadHandlerBuilder::new(),
        ContextMenuHandlerBuilder::new(),
        RequestHandlerBuilder::new(blocker),
        DialogHandlerBuilder::new(),
    )
}

pub(crate) fn target_observer() -> DevToolsMessageObserver {
    TargetObserverBuilder::new()
}

fn id_of(browser: Option<&mut Browser>) -> Option<i64> {
    browser.map(|browser| i64::from(browser.identifier()))
}

/// The iterator of `CefStringList` leaks each string it copies, so this frees the copy itself.
fn first_address(urls: &mut CefStringList) -> Option<String> {
    let list: *mut cef_dll_sys::_cef_string_list_t = urls.into();
    if list.is_null() {
        return None;
    }
    let mut value = cef_dll_sys::cef_string_t {
        str_: std::ptr::null_mut(),
        length: 0,
        dtor: None,
    };
    // SAFETY: CEF keeps the list valid for this call, and `value` owns its copy until cleared.
    unsafe {
        if cef_dll_sys::cef_string_list_size(list) == 0
            || cef_dll_sys::cef_string_list_value(list, 0, &raw mut value) == 0
        {
            return None;
        }
        let address = CefString::from(&raw const value).to_string();
        cef_dll_sys::cef_string_utf16_clear(&raw mut value);
        Some(address)
    }
}

wrap_client! {
    struct ClientBuilder {
        sound: Option<AudioHandler>,
        render: RenderHandler,
        life_span: LifeSpanHandler,
        display: DisplayHandler,
        load: LoadHandler,
        context_menu: ContextMenuHandler,
        requests: RequestHandler,
        dialogs: JsdialogHandler,
    }

    impl Client {
        fn audio_handler(&self) -> Option<AudioHandler> {
            self.sound.clone()
        }

        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(self.context_menu.clone())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.requests.clone())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.dialogs.clone())
        }

        fn on_process_message_received(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _source_process: ProcessId,
            message: Option<&mut ProcessMessage>,
        ) -> c_int {
            let (Some(browser), Some(frame), Some(message)) = (id_of(browser), frame, message) else {
                return 0;
            };
            if CefString::from(&message.name()).to_string() != renderer::FROM_PAGE {
                return 0;
            }
            let Some(said) = message.argument_list().map(|list| CefString::from(&list.string(0)).to_string()) else {
                return 1;
            };
            let frame = CefString::from(&frame.identifier()).to_string();
            engine::with(|engine| engine.page_said(browser, frame, &said));
            1
        }
    }
}

wrap_render_handler! {
    struct RenderHandlerBuilder {
        shared: Rc<Shared>,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let size = self.shared.size.get();
                rect.width = c_int::try_from(size.width).unwrap_or(c_int::MAX);
                rect.height = c_int::try_from(size.height).unwrap_or(c_int::MAX);
            }
        }

        fn screen_info(&self, _browser: Option<&mut Browser>, info: Option<&mut ScreenInfo>) -> c_int {
            let Some(info) = info else { return 0 };
            let size = self.shared.size.get();
            let width = c_int::try_from(size.width.max(SCREEN_WIDTH)).unwrap_or(c_int::MAX);
            let height = c_int::try_from(size.height.max(SCREEN_HEIGHT)).unwrap_or(c_int::MAX);
            info.device_scale_factor = size.scale;
            info.depth = 24;
            info.depth_per_component = 8;
            info.rect = Rect { x: 0, y: 0, width, height };
            info.available_rect = Rect {
                x: 0,
                y: MENU_BAR,
                width,
                height: height - MENU_BAR,
            };
            1
        }

        fn on_paint(
            &self,
            browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: c_int,
            height: c_int,
        ) {
            let (Some(tab), Ok(width), Ok(height)) = (id_of(browser), usize::try_from(width), usize::try_from(height)) else {
                return;
            };
            if type_ != PaintElementType::VIEW {
                return;
            }
            let length = width.checked_mul(height)
                .and_then(|pixels| pixels.checked_mul(4))
                .filter(|length| (1..=isize::MAX as usize).contains(length));
            let Some(length) = length.filter(|_| !buffer.is_null()
                && self.shared.takes(tab, width, height, Painting::Memory)) else {
                missed_paint(&self.shared, tab);
                return;
            };
            // SAFETY: CEF supplies the complete BGRA image for the duration of this callback.
            let pixels = unsafe { std::slice::from_raw_parts(buffer, length) };
            let mut layer = self.shared.layer.borrow_mut();
            let layer = layer.as_mut().filter(|layer| layer.tab == Some(tab));
            #[cfg(target_os = "macos")]
            let local = layer.and_then(|layer| {
                layer.draw_pixels(pixels, width, height, self.shared.size.get(), dirty_rects)
            });
            #[cfg(not(target_os = "macos"))]
            if let Some(layer) = layer {
                let area = damage(dirty_rects, width, height);
                layer.draw_pixels(pixels, width, height, area.top..area.bottom);
            }
            let mut capture = self.shared.capture.borrow_mut();
            if let Some(capture) = capture.as_mut().filter(|capture| capture.tab == tab) {
                let changed = changed(dirty_rects, &self.shared);
                let picture = Picture::Pixels { bgra: pixels, width, height };
                #[cfg(target_os = "macos")]
                let picture = local.unwrap_or(picture);
                capture.encoder.encode(picture, None, changed);
            }
        }

        fn on_accelerated_paint(
            &self,
            browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            let Some(tab) = id_of(browser) else {
                return;
            };
            if type_ != PaintElementType::VIEW {
                return;
            }
            #[cfg(target_os = "macos")]
            {
                let Some(info) = info else {
                    missed_paint(&self.shared, tab);
                    return;
                };
                let surface = info.shared_texture_io_surface;
                // SAFETY: the IOSurface belongs to CEF for the duration of this callback.
                let Some(surface) = (unsafe { surface.cast::<IOSurfaceRef>().as_ref() }) else {
                    missed_paint(&self.shared, tab);
                    return;
                };
                let (width, height) = (surface.width(), surface.height());
                if !self.shared.takes(tab, width, height, Painting::Surface) {
                    missed_paint(&self.shared, tab);
                    return;
                }
                let mut layer = self.shared.layer.borrow_mut();
                let local = layer.as_mut()
                    .filter(|layer| layer.tab == Some(tab))
                    .and_then(|layer| {
                        layer.draw_surface(surface, self.shared.size.get(), dirty_rects)
                    });
                let mut capture = self.shared.capture.borrow_mut();
                if let Some(capture) = capture.as_mut().filter(|capture| capture.tab == tab) {
                    let changed = changed(dirty_rects, &self.shared);
                    // Only our local copy may outlive the callback. With no copy the encoder
                    // must finish reading the original surface before returning.
                    let picture = local.unwrap_or(Picture::Surface(surface));
                    capture.encoder.encode(picture, None, changed);
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (tab, info, dirty_rects);
        }
    }
}

fn missed_paint(shared: &Shared, tab: i64) {
    if let Some(layer) = shared
        .layer
        .borrow_mut()
        .as_mut()
        .filter(|layer| layer.tab == Some(tab))
    {
        layer.invalidate();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    pub(crate) left: usize,
    pub(crate) top: usize,
    pub(crate) right: usize,
    pub(crate) bottom: usize,
}

impl Damage {
    pub(crate) fn full(width: usize, height: usize) -> Self {
        Self {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        }
    }

    pub(crate) fn include(&mut self, next: Self) {
        if self.right == 0 {
            *self = next;
            return;
        }
        self.left = self.left.min(next.left);
        self.top = self.top.min(next.top);
        self.right = self.right.max(next.right);
        self.bottom = self.bottom.max(next.bottom);
    }
}

pub(crate) fn damage(rects: Option<&[Rect]>, width: usize, height: usize) -> Damage {
    let mut area = Damage::default();
    for rect in rects.unwrap_or_default() {
        let (Ok(left), Ok(top), Ok(w), Ok(h)) = (
            usize::try_from(rect.x),
            usize::try_from(rect.y),
            usize::try_from(rect.width),
            usize::try_from(rect.height),
        ) else {
            return Damage::full(width, height);
        };
        let right = left.saturating_add(w);
        let bottom = top.saturating_add(h);
        if w == 0 || h == 0 || right > width || bottom > height {
            return Damage::full(width, height);
        }
        area.include(Damage {
            left,
            top,
            right,
            bottom,
        });
    }
    if area.right == 0 {
        Damage::full(width, height)
    } else {
        area
    }
}

fn changed(dirty_rects: Option<&[Rect]>, shared: &Shared) -> f64 {
    let size = shared.size.get();
    let pixels = |points: u32| f64::from(points) * f64::from(size.scale);
    let page = pixels(size.width) * pixels(size.height);
    let changed = dirty_rects.map_or(page, |rects| {
        rects
            .iter()
            .map(|rect| f64::from(rect.width.max(0)) * f64::from(rect.height.max(0)))
            .sum()
    });
    (changed / page.max(1.0)).min(1.0)
}

wrap_life_span_handler! {
    struct LifeSpanHandlerBuilder {
        origin: Origin,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: c_int,
            _target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: c_int,
            _popup_features: Option<&PopupFeatures>,
            window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut c_int>,
        ) -> c_int {
            let (Some(opener), Some(window_info), Some(client)) = (id_of(browser), window_info, client) else {
                return 1;
            };
            let Some((origin, shared)) = engine::with(|engine| engine.place_popup(opener, target_disposition)).flatten() else {
                return 1;
            };
            *window_info = engine::window_info();
            *client = Some(new(origin, shared));
            0
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                engine::after_created(browser, self.origin);
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                engine::before_close(browser);
            }
        }
    }
}

wrap_display_handler! {
    struct DisplayHandlerBuilder;

    impl DisplayHandler {
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let (Some(tab), Some(title)) = (id_of(browser), title) else { return };
            engine::with(|engine| engine.title(tab, title.to_string()));
        }

        fn on_address_change(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            let (Some(tab), Some(frame), Some(url)) = (id_of(browser), frame, url) else { return };
            if frame.is_main() == 1 {
                engine::with(|engine| engine.address(tab, url.to_string()));
            }
        }

        fn on_favicon_urlchange(&self, browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let Some(browser) = browser else { return };
            let tab = i64::from(browser.identifier());
            let address = icon_urls.and_then(first_address).unwrap_or_default();
            if engine::with(|engine| engine.icon_named(tab, &address)) == Some(true)
                && let Some(host) = browser.host()
            {
                let mut fetched = IconBuilder::new(tab);
                host.download_image(Some(&CefString::from(address.as_str())), 1, ICON_PIXELS, 0, Some(&mut fetched));
            }
        }

        fn on_cursor_change(
            &self,
            browser: Option<&mut Browser>,
            _cursor: CursorHandle,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> c_int {
            if let Some(tab) = id_of(browser) {
                engine::with(|engine| engine.shape(tab, cursor::css_name(type_)));
            }
            1
        }
    }
}

wrap_download_image_callback! {
    struct IconBuilder {
        tab: i64,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(&self, image_url: Option<&CefString>, _http_status_code: c_int, image: Option<&mut Image>) {
            let address = image_url.map_or_default(CefString::to_string);
            let png = image
                .and_then(|image| {
                    // `as_png` returns None when the width and height out pointers are null.
                    let (mut width, mut height) = (0, 0);
                    image.as_png(1.0, 1, Some(&mut width), Some(&mut height))
                })
                .map_or_default(|png| {
                    let mut bytes = vec![0; png.size()];
                    png.data(Some(&mut bytes), 0);
                    bytes
                });
            engine::with(|engine| engine.icon(self.tab, &address, &png));
        }
    }
}

wrap_load_handler! {
    struct LoadHandlerBuilder;

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            browser: Option<&mut Browser>,
            is_loading: c_int,
            _can_go_back: c_int,
            _can_go_forward: c_int,
        ) {
            if let Some(tab) = id_of(browser) {
                engine::with(|engine| engine.loading(tab, is_loading != 0));
            }
        }

        fn on_load_start(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            let (Some(browser), Some(frame)) = (browser, frame) else {
                return;
            };
            // Navigation can replace the focused widget, particularly in a
            // popup. A late navigation in a background tab must stay blurred.
            let tab = i64::from(browser.identifier());
            if frame.is_main() == 1
                && let Some(Some(active)) = engine::with(|engine| engine.navigation_started(tab))
                && let Some(host) = browser.host()
            {
                host.set_focus(c_int::from(active));
            }
        }
    }
}

fn separate_link(disposition: WindowOpenDisposition, user_gesture: bool, address: &str) -> bool {
    user_gesture
        && matches!(
            disposition,
            WindowOpenDisposition::NEW_BACKGROUND_TAB
                | WindowOpenDisposition::NEW_FOREGROUND_TAB
                | WindowOpenDisposition::NEW_WINDOW
        )
        && (address.starts_with("https://") || address.starts_with("http://"))
}

wrap_request_handler! {
    struct RequestHandlerBuilder {
        blocker: Option<ResourceRequestHandler>,
    }

    impl RequestHandler {
        // Alloy would navigate the source tab for a modified link click.
        // Use the same opener and focus rules as a popup in this window.
        fn on_open_urlfrom_tab(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            disposition: WindowOpenDisposition,
            user_gesture: c_int,
        ) -> c_int {
            let (Some(opener), Some(url)) = (id_of(browser), target_url) else {
                return 0;
            };
            if !separate_link(disposition, user_gesture != 0, &url.to_string()) {
                return 0;
            }
            let Some((origin, shared)) = engine::with(|engine| engine.place_popup(opener, disposition)).flatten() else {
                return 0;
            };
            engine::create_tab(origin, shared, url)
        }

        // CEF handles cookies itself for any request with a handler, bypassing Chromium's settings.
        fn resource_request_handler(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            is_navigation: c_int,
            _is_download: c_int,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut c_int>,
        ) -> Option<ResourceRequestHandler> {
            let mut browser = browser;
            let mut request = request;
            let blocker = self.blocker.as_ref()?;
            // Reset per-tab blocked counts on the IO thread at main-frame navigation so early
            // subresources blocked before UI-thread on_load_start are never wiped.
            if is_navigation != 0
                && request
                    .as_deref_mut()
                    .is_some_and(|req| req.resource_type() == ResourceType::MAIN_FRAME)
                && let Some(tab) = id_of(browser.as_deref_mut())
            {
                filters::reset(tab);
                crate::engine::blocked_soon();
            }
            filters::blocks_request(browser, request).then(|| blocker.clone())
        }

        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            _status: TerminationStatus,
            _error_code: c_int,
            _error_string: Option<&CefString>,
        ) {
            if let Some(browser) = browser {
                engine::page_process_ended(browser);
            }
        }
    }
}

fn take_dialog(
    browser: Option<&mut Browser>,
    kind: DialogKind,
    message: Option<&CefString>,
    text: Option<&CefString>,
    callback: Option<&mut JsdialogCallback>,
) -> bool {
    let (Some(tab), Some(callback)) = (id_of(browser), callback) else {
        return false;
    };
    let words = |text: Option<&CefString>| text.map_or_default(CefString::to_string);
    let dialog = Dialog {
        kind,
        message: words(message),
        text: words(text),
    };
    engine::with(|engine| engine.dialog_opened(tab, dialog, callback.clone())).unwrap_or(false)
}

wrap_jsdialog_handler! {
    struct DialogHandlerBuilder;

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            suppress_message: Option<&mut c_int>,
        ) -> c_int {
            let kind = match dialog_type {
                JsdialogType::CONFIRM => DialogKind::Confirm,
                JsdialogType::PROMPT => DialogKind::Prompt,
                _ => DialogKind::Alert,
            };
            if take_dialog(browser, kind, message_text, default_prompt_text, callback) {
                return 1;
            }
            if let Some(suppress) = suppress_message {
                *suppress = 1;
            }
            0
        }

        fn on_before_unload_dialog(
            &self,
            browser: Option<&mut Browser>,
            message_text: Option<&CefString>,
            _is_reload: c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> c_int {
            let mut callback = callback.cloned();
            if !take_dialog(browser, DialogKind::Beforeunload, message_text, None, callback.as_mut())
                && let Some(callback) = callback
            {
                callback.cont(1, None);
            }
            1
        }

        fn on_reset_dialog_state(&self, browser: Option<&mut Browser>) {
            if let Some(tab) = id_of(browser) {
                engine::with(|engine| engine.take_dialog(tab));
            }
        }

        fn on_dialog_closed(&self, browser: Option<&mut Browser>) {
            if let Some(tab) = id_of(browser) {
                engine::with(|engine| engine.take_dialog(tab));
            }
        }
    }
}

wrap_context_menu_handler! {
    struct ContextMenuHandlerBuilder;

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
            }
            let (Some(tab), Some(params)) = (id_of(browser), params) else { return };
            let selection = CefString::from(&params.selection_text()).to_string();
            let link = CefString::from(&params.link_url()).to_string();
            let link = (!link.is_empty()).then_some(link);
            engine::with(|engine| engine.context(tab, selection, link));
        }
    }
}

wrap_dev_tools_message_observer! {
    struct TargetObserverBuilder;

    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(
            &self,
            browser: Option<&mut Browser>,
            _message_id: c_int,
            success: c_int,
            result: Option<&[u8]>,
        ) {
            let (Some(browser), Some(result)) = (id_of(browser), result) else { return };
            if success != 1 {
                return;
            }
            let target = serde_json::from_slice::<serde_json::Value>(result)
                .ok()
                .and_then(|result| result["targetInfo"]["targetId"].as_str().map(str::to_owned));
            if let Some(target) = target {
                engine::with(|engine| engine.target_known(browser, target));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Damage, Rect, WindowOpenDisposition as Open, damage, separate_link};

    #[test]
    fn dirty_rectangles_cover_all_changes_or_fall_back_to_the_full_frame() {
        let a = Rect {
            x: 15,
            y: 1,
            width: 2,
            height: 6,
        };
        let b = Rect {
            x: 3,
            y: 5,
            width: 4,
            height: 8,
        };
        assert_eq!(
            damage(Some(&[a.clone(), b.clone()]), 17, 13),
            Damage {
                left: 3,
                top: 1,
                right: 17,
                bottom: 13
            }
        );
        for rects in [
            None,
            Some(vec![]),
            Some(vec![a.clone(), Rect { x: -1, ..b.clone() }]),
            Some(vec![b, Rect { width: 3, ..a }]),
        ] {
            assert_eq!(damage(rects.as_deref(), 17, 13), Damage::full(17, 13));
        }
    }

    #[test]
    fn only_explicit_web_links_open_another_tab() {
        let link = "https://example.com/path";
        for disposition in [
            Open::NEW_BACKGROUND_TAB,
            Open::NEW_FOREGROUND_TAB,
            Open::NEW_WINDOW,
        ] {
            assert!(separate_link(disposition, true, link));
            assert!(!separate_link(disposition, false, link));
        }
        assert!(separate_link(
            Open::NEW_BACKGROUND_TAB,
            true,
            "http://localhost/"
        ));
        assert!(!separate_link(Open::CURRENT_TAB, true, link));
        for address in [
            "file:///page",
            "about:blank",
            "mailto:info@example.com",
            "blob:https://example.com/id",
        ] {
            assert!(!separate_link(Open::NEW_BACKGROUND_TAB, true, address));
        }
    }
}
