// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Ad & tracker blocking engine backed by WebKitUserContentManager (CSS + JS + URL rules).

use crate::ffi::{
    to_cstring, webkit_user_content_manager_add_script,
    webkit_user_content_manager_add_style_sheet, webkit_user_content_manager_remove_all_scripts,
    webkit_user_content_manager_remove_all_style_sheets, webkit_user_script_new,
    webkit_user_script_unref, webkit_user_style_sheet_new, webkit_user_style_sheet_unref,
    WebKitUserContentManager, WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES,
    WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START, WEBKIT_USER_STYLE_LEVEL_USER,
};
use std::ptr;

/// Well-known advertising and cross-site tracking hostnames.
pub const BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "connect.facebook.net",
    "pixel.facebook.com",
    "ads-twitter.com",
    "analytics.twitter.com",
    "amazon-adsystem.com",
    "adnxs.com",
    "adsrvr.org",
    "adroll.com",
    "criteo.com",
    "criteo.net",
    "outbrain.com",
    "taboola.com",
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "mc.yandex.ru",
    "an.yandex.ru",
    "ad.doubleclick.net",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "chartbeat.com",
    "newrelic.com",
    "omtrdc.net",
    "demdex.net",
    "krxd.net",
    "bluekai.com",
    "moatads.com",
];

/// Cosmetic CSS selectors hiding common ad slots, sponsored units, and tracking pixels.
pub const COSMETIC_SELECTORS: &[&str] = &[
    "ins.adsbygoogle",
    "[id^=\"google_ads_iframe\"]",
    "[id^=\"div-gpt-ad\"]",
    "[data-ad-slot]",
    "[data-ad-client]",
    "[data-google-query-id]",
    ".ad-banner",
    ".ad-container",
    ".ad-wrapper",
    ".ad-slot",
    ".ad-unit",
    ".adsbox",
    ".advert",
    ".advertisement",
    ".sponsored-content",
    ".sponsored-post",
    ".taboola-widget",
    "#taboola-below-article-thumbnails",
    ".OUTBRAIN",
    "iframe[src*=\"doubleclick.net\"]",
    "iframe[src*=\"googlesyndication.com\"]",
    "iframe[src*=\"amazon-adsystem.com\"]",
    "iframe[src*=\"outbrain.com\"]",
    "iframe[src*=\"taboola.com\"]",
];

/// Builds the cosmetic adblock stylesheet injected into WebKit pages.
pub fn build_cosmetic_css() -> String {
    let mut css = String::with_capacity(COSMETIC_SELECTORS.len() * 32 + 64);
    for (idx, selector) in COSMETIC_SELECTORS.iter().enumerate() {
        if idx > 0 {
            css.push_str(",\n");
        }
        css.push_str(selector);
    }
    css.push_str(" {\n  display: none !important;\n  visibility: hidden !important;\n  min-height: 0 !important;\n  max-height: 0 !important;\n}\n");
    css
}

/// Builds the document-start JavaScript shield blocking tracker beacons, XHR/fetch ads, and ad scripts.
pub fn build_blocker_script() -> String {
    let domains_json = serde_json::to_string(BLOCKED_DOMAINS).unwrap_or_else(|_| "[]".to_string());
    format!(
        r#"(function() {{
  if (window.__rustfishAdblockInstalled) return;
  window.__rustfishAdblockInstalled = true;
  const BLOCKED = {domains_json};
  function isBlocked(raw) {{
    if (!raw || typeof raw !== 'string') return false;
    try {{
      const u = new URL(raw, window.location.href);
      const host = u.hostname.toLowerCase();
      for (let i = 0; i < BLOCKED.length; i++) {{
        const d = BLOCKED[i];
        if (host === d || host.endsWith('.' + d)) return true;
      }}
    }} catch (_) {{}}
    return false;
  }}

  if (typeof window.fetch === 'function') {{
    const origFetch = window.fetch.bind(window);
    window.fetch = function(input, init) {{
      const url = typeof input === 'string' ? input : (input && input.url ? input.url : '');
      if (isBlocked(url)) {{
        return Promise.resolve(new Response('', {{ status: 204, statusText: 'Blocked' }}));
      }}
      return origFetch(input, init);
    }};
  }}

  if (window.XMLHttpRequest && XMLHttpRequest.prototype) {{
    const origOpen = XMLHttpRequest.prototype.open;
    const origSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function(method, url) {{
      this.__rfBlocked = isBlocked(typeof url === 'string' ? url : String(url || ''));
      return origOpen.apply(this, arguments);
    }};
    XMLHttpRequest.prototype.send = function() {{
      if (this.__rfBlocked) {{
        try {{ this.abort(); }} catch (_) {{}}
        return;
      }}
      return origSend.apply(this, arguments);
    }};
  }}

  if (navigator && typeof navigator.sendBeacon === 'function') {{
    const origBeacon = navigator.sendBeacon.bind(navigator);
    navigator.sendBeacon = function(url, data) {{
      if (isBlocked(url)) return true;
      return origBeacon(url, data);
    }};
  }}

  const origCreateElement = Document.prototype.createElement;
  Document.prototype.createElement = function(tagName) {{
    const el = origCreateElement.apply(this, arguments);
    const lower = String(tagName || '').toLowerCase();
    if (lower === 'script' || lower === 'iframe') {{
      const desc = Object.getOwnPropertyDescriptor(el.__proto__, 'src')
        || Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'src');
      if (desc && desc.set && desc.get) {{
        Object.defineProperty(el, 'src', {{
          configurable: true,
          get: function() {{ return desc.get.call(this); }},
          set: function(val) {{
            if (isBlocked(String(val || ''))) return;
            desc.set.call(this, val);
          }}
        }});
      }}
    }}
    return el;
  }};
}})();
"#
    )
}

/// Checks whether a URL's hostname matches any blocked advertising or tracking domain.
pub fn is_blocked_url(url: &str) -> bool {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("//"));
    let Some(rest) = without_scheme else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }

    BLOCKED_DOMAINS
        .iter()
        .any(|&domain| host == domain || host.ends_with(&format!(".{domain}")))
}

/// Applies or removes RustFish adblock stylesheets and scripts on a `WebKitUserContentManager`.
pub unsafe fn apply_to_user_content_manager(
    manager: *mut WebKitUserContentManager,
    enabled: bool,
) {
    if manager.is_null() {
        return;
    }
    webkit_user_content_manager_remove_all_style_sheets(manager);
    webkit_user_content_manager_remove_all_scripts(manager);

    if !enabled {
        return;
    }

    let css = to_cstring(&build_cosmetic_css());
    let sheet = webkit_user_style_sheet_new(
        css.as_ptr(),
        WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES,
        WEBKIT_USER_STYLE_LEVEL_USER,
        ptr::null(),
        ptr::null(),
    );
    if !sheet.is_null() {
        webkit_user_content_manager_add_style_sheet(manager, sheet);
        webkit_user_style_sheet_unref(sheet);
    }

    let js = to_cstring(&build_blocker_script());
    let script = webkit_user_script_new(
        js.as_ptr(),
        WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES,
        WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START,
        ptr::null(),
        ptr::null(),
    );
    if !script.is_null() {
        webkit_user_content_manager_add_script(manager, script);
        webkit_user_script_unref(script);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_blocked_ad_and_tracker_domains() {
        assert!(is_blocked_url("https://doubleclick.net/pixel"));
        assert!(is_blocked_url("https://stats.g.doubleclick.net/collect?v=2"));
        assert!(is_blocked_url("http://www.google-analytics.com/analytics.js"));
        assert!(is_blocked_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js"));
        assert!(is_blocked_url("https://connect.facebook.net/en_US/fbevents.js"));
        assert!(is_blocked_url("//cdn.taboola.com/libtrc/loader.js"));

        assert!(!is_blocked_url("https://kde.org"));
        assert!(!is_blocked_url("https://plasma-mobile.org/blog"));
        assert!(!is_blocked_url("https://notdoubleclick.net/page"));
        assert!(!is_blocked_url("about:home"));
    }

    #[test]
    fn generates_valid_cosmetic_css_and_blocker_js() {
        let css = build_cosmetic_css();
        assert!(css.contains("ins.adsbygoogle"));
        assert!(css.contains("display: none !important;"));

        let js = build_blocker_script();
        assert!(js.contains("__rustfishAdblockInstalled"));
        assert!(js.contains("doubleclick.net"));
        assert!(js.contains("navigator.sendBeacon"));
        assert!(js.contains("XMLHttpRequest.prototype.open"));
    }
}
