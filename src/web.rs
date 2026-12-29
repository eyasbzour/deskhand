//! Web pages: which one a browser window shows, and which ones stay closed to Claude.
use crate::win::{refuse, Res};

// Settings, saved passwords and extensions, password managers among them.
const PRIVATE: [&str; 10] =
    ["chrome", "edge", "brave", "opera", "vivaldi", "about", "devtools", "chrome-extension", "moz-extension", "extension"];
const HARMLESS: [&str; 8] = [
    "chrome://newtab", "chrome://new-tab-page", "edge://newtab", "brave://newtab", "about:blank", "about:srcdoc", "about:newtab",
    "about:home",
];

pub fn private(address: &str) -> bool {
    let address = address.to_lowercase();
    let address = address.split('#').next().unwrap_or_default();
    let scheme = address.split(':').next().unwrap_or_default();
    PRIVATE.contains(&scheme) && !HARMLESS.iter().any(|page| address.trim_end_matches('/') == *page)
}

/// True for the pages where a click could answer one of Claude's own permission prompts.
pub fn claudes(address: &str) -> bool {
    let rest = address.split_once("://").map_or("", |(_, rest)| rest);
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default().split(':').next().unwrap_or_default().to_lowercase();
    let host = host.trim_end_matches('.');
    ["claude.ai", "claude.com"].iter().any(|own| host == *own || host.ends_with(&format!(".{own}")))
}

/// An address that is safe to hand to a browser on its command line.
pub fn address(text: &str) -> Res<String> {
    let text = text.trim();
    let full = if text.contains("://") { text.to_string() } else { format!("https://{text}") };
    let web = ["http://", "https://"].iter().any(|start| full.to_lowercase().starts_with(start));
    let host = full.split(['/', '?', '#']).nth(2).unwrap_or_default();
    let (name, port) = host.rsplit_once(':').filter(|_| !host.ends_with(']')).unwrap_or((host, "0"));
    let named = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || ".-_[]:".contains(c)) && port.parse::<u16>().is_ok();
    if !web || !named || full.contains(|c: char| c.is_whitespace() || c.is_control() || c == '"') {
        return refuse(format!("{text} is not a web address such as https://example.com/page."));
    }
    Ok(full)
}
