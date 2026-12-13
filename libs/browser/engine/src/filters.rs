use std::{
    collections::{HashMap, HashSet},
    fs,
    path::PathBuf,
    sync::{LazyLock, Mutex, OnceLock, PoisonError, RwLock},
};

use adblock::{
    Engine,
    lists::{FilterSet, ParseOptions, RuleTypes},
    request::Request as Asked,
};
use cef::*;
use shared_browser::adblock::{normalize_host, page_host};

struct Config {
    enabled: bool,
    excluded: HashSet<String>,
}

static FILTERS: OnceLock<Engine> = OnceLock::new();
static CONFIG: LazyLock<RwLock<Config>> = LazyLock::new(|| {
    RwLock::new(Config {
        enabled: true,
        excluded: HashSet::new(),
    })
});
static BLOCKED: LazyLock<Mutex<HashMap<i64, u32>>> = LazyLock::new(Mutex::default);

const KINDS: [(ResourceType, &str); 18] = [
    (ResourceType::SUB_FRAME, "subdocument"),
    (ResourceType::NAVIGATION_PRELOAD_SUB_FRAME, "subdocument"),
    (ResourceType::STYLESHEET, "stylesheet"),
    (ResourceType::SCRIPT, "script"),
    (ResourceType::WORKER, "script"),
    (ResourceType::SHARED_WORKER, "script"),
    (ResourceType::SERVICE_WORKER, "script"),
    (ResourceType::IMAGE, "image"),
    (ResourceType::FAVICON, "image"),
    (ResourceType::FONT_RESOURCE, "font"),
    (ResourceType::OBJECT, "object"),
    (ResourceType::PLUGIN_RESOURCE, "object"),
    (ResourceType::MEDIA, "media"),
    (ResourceType::XHR, "xmlhttprequest"),
    (ResourceType::PING, "ping"),
    (ResourceType::CSP_REPORT, "csp_report"),
    (ResourceType::SUB_RESOURCE, "other"),
    (ResourceType::PREFETCH, "other"),
];

pub(crate) fn load() {
    let Some(folder) = folder() else {
        return;
    };
    let started = std::thread::Builder::new()
        .name("kodosi-filters".to_owned())
        .spawn(move || {
            let Ok(lists) = fs::read_dir(folder) else {
                return;
            };
            let texts = lists
                .flatten()
                .filter_map(|list| fs::read_to_string(list.path()).ok());
            drop(FILTERS.set(network_filters(texts)));
        });
    drop(started);
}

fn network_filters(lists: impl IntoIterator<Item = String>) -> Engine {
    // CEF only asks us to cancel requests. No renderer consumes cosmetic selectors.
    let options = ParseOptions {
        rule_types: RuleTypes::NetworkOnly,
        ..Default::default()
    };
    let mut set = FilterSet::new(false);
    for text in lists {
        set.add_filter_list(text, options);
    }
    Engine::new_with_filter_set(set)
}

fn folder() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let beside = program.parent()?;
    Some(if cfg!(target_os = "macos") {
        beside.parent()?.join("Resources").join("filters")
    } else {
        beside.join("filters")
    })
}

fn kind(resource: ResourceType) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(known, _)| *known == resource)
        .map(|(_, kind)| *kind)
}

pub(crate) fn configure(enabled: bool, excluded: Vec<String>) {
    let mut config = CONFIG.write().unwrap_or_else(PoisonError::into_inner);
    config.enabled = enabled;
    config.excluded = excluded
        .into_iter()
        .filter_map(|host| normalize_host(&host))
        .collect();
}

pub(crate) fn reset(tab: i64) {
    BLOCKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&tab);
}

pub(crate) fn blocked(tab: i64) -> u32 {
    BLOCKED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&tab)
        .copied()
        .unwrap_or(0)
}

fn record_blocked(tab: i64) {
    let mut counts = BLOCKED.lock().unwrap_or_else(PoisonError::into_inner);
    let count = counts.entry(tab).or_insert(0);
    *count = count.saturating_add(1);
}

fn allows_page(page: &str) -> bool {
    let config = CONFIG.read().unwrap_or_else(PoisonError::into_inner);
    if !config.enabled {
        return true;
    }
    !config.excluded.is_empty()
        && page_host(page).is_some_and(|host| config.excluded.contains(&host))
}

pub(crate) fn blocks_request(browser: Option<&mut Browser>, request: Option<&mut Request>) -> bool {
    let (Some(browser), Some(request), Some(filters)) = (browser, request, FILTERS.get()) else {
        return false;
    };
    let Some(kind) = kind(request.resource_type()) else {
        return false;
    };
    let page = browser
        .main_frame()
        .map_or_default(|frame| CefString::from(&frame.url()).to_string());
    if allows_page(&page) {
        return false;
    }
    let url = CefString::from(&request.url()).to_string();
    let method = CefString::from(&request.method()).to_string();
    let blocked = Asked::new(&url, &page, kind, &method)
        .is_ok_and(|asked| filters.check_network_request(&asked).should_block());
    if blocked {
        record_blocked(i64::from(browser.identifier()));
        crate::engine::blocked_soon();
    }
    blocked
}

pub(crate) fn blocker() -> ResourceRequestHandler {
    BlockerBuilder::new()
}

wrap_resource_request_handler! {
    struct BlockerBuilder;

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            ReturnValue::CANCEL
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_filters_respect_exceptions_across_lists_without_building_cosmetic_rules() {
        let filters = network_filters([
            "||ads.example^$script\nreader.example##.sponsored".to_owned(),
            "@@||ads.example/player.js$script,domain=reader.example".to_owned(),
        ]);
        let page = "https://reader.example/story";
        let blocks = |url, kind| {
            let request = Asked::new(url, page, kind, "GET").unwrap();
            filters.check_network_request(&request).should_block()
        };
        assert!(blocks("https://ads.example/tracker.js", "script"));
        assert!(!blocks("https://ads.example/player.js", "script"));
        assert!(!blocks("https://ads.example/image.jpg", "image"));
        assert!(
            filters
                .url_cosmetic_resources(page)
                .hide_selectors
                .is_empty()
        );
    }
}
