use super::{Link, Medium, Wakes, unix};

pub(super) fn links() -> Vec<Link> {
    unix::cards()
        .into_values()
        .filter_map(|card| {
            let (address, prefix) = card.address?;
            Some(Link {
                index: card.index,
                medium: Medium::Radio,
                hardware: None,
                address,
                prefix,
                router: None,
                wakes: Wakes::Unknown,
            })
        })
        .collect()
}

pub(super) const fn fast_startup() -> bool {
    false
}
