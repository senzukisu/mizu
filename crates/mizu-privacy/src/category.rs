//! What a blocked host is for, so Shield can say "12 ads, 4 analytics" instead of a bare number.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Ads,
    Analytics,
    Social,
    Other,
}

const ADS: &[&str] = &[
    "doubleclick.net", "googlesyndication.com", "googleadservices.com", "adservice.google.com", "adnxs.com", "rubiconproject.com",
    "pubmatic.com", "openx.net", "casalemedia.com", "adsrvr.org", "criteo.com", "criteo.net", "taboola.com", "outbrain.com",
    "smartadserver.com", "adform.net", "yieldmo.com", "sharethrough.com", "teads.tv", "bidswitch.net", "33across.com", "lijit.com",
    "sovrn.com", "media.net", "amazon-adsystem.com", "advertising.com", "adcolony.com", "inmobi.com", "popads.net",
    "propellerads.com", "adsterra.com", "exoclick.com", "juicyads.com", "mgid.com", "revcontent.com", "moatads.com", "unityads.unity3d.com",
    "applovin.com", "id5-sync.com", "imasdk.googleapis.com", "fundingchoicesmessages.google.com",
];
const ANALYTICS: &[&str] = &[
    "google-analytics.com", "googletagmanager.com", "scorecardresearch.com", "quantserve.com", "quantcount.com", "hotjar.com", "hotjar.io",
    "clarity.ms", "mixpanel.com", "segment.com", "segment.io", "amplitude.com", "fullstory.com", "mouseflow.com", "crazyegg.com",
    "newrelic.com", "nr-data.net", "chartbeat.com", "chartbeat.net", "parsely.com", "optimizely.com", "branch.io", "adjust.com",
    "appsflyer.com", "omtrdc.net", "demdex.net", "2o7.net", "cloudflareinsights.com", "sentry.io", "bugsnag.com", "heapanalytics.com",
    "statcounter.com", "matomo.cloud", "krxd.net", "bluekai.com",
];
const SOCIAL: &[&str] = &[
    "facebook.net", "facebook.com", "connect.facebook.net", "ads-twitter.com", "platform.twitter.com", "analytics.twitter.com", "ads.linkedin.com",
    "snap.licdn.com", "ct.pinterest.com", "analytics.tiktok.com", "sc-static.net", "tr.snapchat.com", "addthis.com", "sharethis.com",
    "disqus.com", "redditstatic.com",
];

fn within(host: &str, list: &[&str]) -> bool {
    list.iter().any(|d| host == *d || host.strip_suffix(d).is_some_and(|rest| rest.ends_with('.')))
}

pub fn category(host: &str) -> Category {
    let host = host.to_ascii_lowercase();
    if within(&host, ADS) {
        return Category::Ads;
    }
    if within(&host, SOCIAL) {
        return Category::Social;
    }
    if within(&host, ANALYTICS) {
        return Category::Analytics;
    }
    // Hosts nobody listed often say what they are: ads.example.com, stats.example.com.
    let labels: Vec<&str> = host.split('.').collect();
    let own = &labels[..labels.len().saturating_sub(2)];
    own.iter().map(|l| by_name(l.trim_end_matches(|c: char| c.is_ascii_digit()))).find(|c| *c != Category::Other).unwrap_or(Category::Other)
}

fn by_name(label: &str) -> Category {
    match label {
        "ad" | "ads" | "adserver" | "adservice" | "banner" | "banners" | "pagead" => Category::Ads,
        "analytics" | "stats" | "stat" | "metrics" | "telemetry" | "track" | "tracker" | "tracking" | "pixel" | "beacon" | "log" | "logs" | "counter" | "collect" | "events" => Category::Analytics,
        _ => Category::Other,
    }
}

/// Totals by kind, for `(host, count)` pairs: ads, analytics, social, other.
pub fn totals<'a>(hosts: impl Iterator<Item = (&'a String, u64)>) -> [u64; 4] {
    let mut out = [0; 4];
    for (host, n) in hosts {
        out[category(host) as usize] += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_common_hosts_and_guesses_the_rest() {
        assert_eq!(category("securepubads.g.doubleclick.net"), Category::Ads);
        assert_eq!(category("www.google-analytics.com"), Category::Analytics);
        assert_eq!(category("connect.facebook.net"), Category::Social);
        assert_eq!(category("ads2.example.com"), Category::Ads);
        assert_eq!(category("stats.example.com"), Category::Analytics);
        assert_eq!(category("notdoubleclick.net"), Category::Other);
        let v = [("ads.a.b".to_owned(), 2), ("x.y".to_owned(), 1)];
        assert_eq!(totals(v.iter().map(|(h, n)| (h, *n))), [2, 0, 0, 1]);
    }
}
