//! Tracking parameters in links (`utm_source`, `gclid`, `fbclid` …): they say where a click
//! came from and are not needed to open the page.

/// Parameters that only identify a click, a visitor or a campaign.
const EXACT: [&str; 44] = [
    "gclid", "gclsrc", "gbraid", "wbraid", "dclid", "gad_source", "gad_campaignid", "srsltid", "fbclid", "fb_action_ids",
    "fb_action_types", "fb_source", "msclkid", "ttclid", "twclid", "li_fat_id", "igshid", "igsh", "epik", "yclid", "ysclid",
    "_openstat", "mc_cid", "mc_eid", "mkt_tok", "vero_id", "vero_conv", "_hsenc", "_hsmi", "__hssc", "__hstc", "__hsfp",
    "hsctatracking", "oly_enc_id", "oly_anon_id", "_kx", "ml_subscriber", "ml_subscriber_hash", "rb_clickid", "s_cid",
    "wickedid", "cvid", "oicd", "_branch_match_id",
];
const PREFIXES: [&str; 3] = ["utm_", "pk_", "mtm_"];

fn is_tracking(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    EXACT.contains(&n.as_str()) || PREFIXES.iter().any(|p| n.starts_with(p))
}

/// `url` without its tracking parameters, or `None` when it has none. Everything else is kept
/// byte for byte (sites sign their query strings).
pub fn clean(url: &str) -> Option<String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return None;
    }
    let (rest, fragment) = match url.split_once('#') {
        Some((r, f)) => (r, Some(f)),
        None => (url, None),
    };
    let (base, query) = rest.split_once('?')?;
    let kept: Vec<&str> = query.split('&').filter(|p| !is_tracking(p.split('=').next().unwrap_or_default())).collect();
    if kept.len() == query.split('&').count() {
        return None;
    }
    let mut out = base.to_owned();
    if kept.iter().any(|p| !p.is_empty()) {
        out.push('?');
        out.push_str(&kept.join("&"));
    }
    if let Some(f) = fragment {
        out.push('#');
        out.push_str(f);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::clean;

    #[test]
    fn removes_only_tracking() {
        assert_eq!(clean("https://a.b/p?utm_source=x&id=1&fbclid=z#top").as_deref(), Some("https://a.b/p?id=1#top"));
        assert_eq!(clean("https://a.b/?UTM_Medium=x").as_deref(), Some("https://a.b/"));
        assert_eq!(clean("https://a.b/?q=a+b%20c&gclid=1").as_deref(), Some("https://a.b/?q=a+b%20c"));
    }

    #[test]
    fn leaves_everything_else() {
        for u in ["https://a.b/", "https://a.b/?id=1", "https://a.b/?q=utm_source", "https://a.b/#?utm_source=1", "mizu://x/?utm_a=1", "https://a.b/?"] {
            assert_eq!(clean(u), None, "{u}");
        }
    }
}
