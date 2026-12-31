//! Lists used by the privacy features. Kept in one place so they are easy to extend.

/// Query parameters that only exist to follow you around. Matched case-insensitively;
/// a trailing `*` matches any suffix.
pub const TRACKING_PARAMS: &[&str] = &[
    "utm_*", "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "yclid",
    "twclid", "ttclid", "li_fat_id", "igshid", "igsh", "mc_cid", "mc_eid", "mc_tc", "_hsenc",
    "_hsmi", "__hssc", "__hstc", "__hsfp", "hsctatracking", "hsa_*", "mkt_tok", "vero_id",
    "vero_conv", "oly_enc_id", "oly_anon_id", "_openstat", "s_cid", "s_kwcid", "ef_id",
    "elqtrackid", "elqtrack", "elq", "elqaid", "elqat", "elqcampaignid", "trk_*", "pk_*",
    "piwik_*", "mtm_*", "matomo_*", "wt_mc", "wt.mc_id", "wickedid", "rb_clickid", "spm",
    "scm", "_branch_match_id", "_bta_tid", "_bta_c", "_ke", "__s", "dm_i", "epik", "sc_cid",
    "sc_channel", "srsltid", "ml_subscriber", "ml_subscriber_hash", "cmpid", "campaignid",
    "campaign_id", "mbid", "ncid", "nr_email_referer", "sourceid", "itm_*", "at_medium",
    "at_campaign", "ga_*", "_ga", "_gl", "cvid", "oicd", "guce_referrer", "guce_referrer_sig",
    "ck_subscriber_id", "bsft_*", "sfmc_*", "sfmc_id", "et_cid", "et_rid", "j", "jb", "mid",
    "sfmc_activityid", "ueid", "email_token", "email_source",
];

/// The few ambiguous short names above are only stripped on hosts that are known to use them
/// for tracking; everywhere else they could be real parameters.
pub const AMBIGUOUS_PARAMS: &[&str] = &["j", "jb", "mid", "l", "u", "spm", "scm", "__s", "elq"];

/// Hosts whose only job is to count opens or clicks. A link or image is matched when its host
/// equals an entry or ends with `.entry`.
pub const TRACKER_HOSTS: &[&str] = &[
    "list-manage.com", "mailchimp.com", "mcusercontent.com/track", "sendgrid.net", "mailgun.org",
    "mandrillapp.com", "sparkpostmail.com", "spgo.io", "mailjet.com", "mjt.lu", "postmarkapp.com",
    "pstmrk.it", "sendinblue.com", "sibautomation.com", "brevo.com", "klclick.com", "klclick1.com",
    "klclick2.com", "klclick3.com", "trk.klclick.com", "hubspotemail.net", "hubspotlinks.com",
    "hs-sites.com/e2t", "hsforms.com", "t.sidekickopen.com", "sidekickopen.com", "mixmax.com",
    "mailtrack.io", "yesware.com", "bananatag.com", "getnotify.com", "streak.com/a", "cirrusinsight.com",
    "superhuman.com/track", "customer.io", "customeriomail.com", "iterable.com", "links.iterable.com",
    "exacttarget.com", "exct.net", "sfmc-content.com", "pardot.com", "mktotracking.com", "mktoweb.com",
    "marketo.com", "eloqua.com", "en25.com", "createsend.com", "createsend1.com", "cmail19.com",
    "cmail20.com", "campaign-archive.com", "constantcontact.com", "rs6.net", "ctctcdn.com",
    "aweber.com", "awstrack.me", "r.mailjet.com", "emltrk.com", "litmus.com", "email-analytics.com",
    "doubleclick.net", "google-analytics.com", "googleadservices.com", "omtrdc.net", "demdex.net",
    "moengage.com", "braze.com", "appboy.com", "bnc.lt", "app.link", "onelink.me", "adj.st",
    "substackcdn.com/open", "email.mg.substack.com", "beehiiv.com/ss/o", "convertkit-mail.com",
    "convertkit-mail2.com", "ck.page/track", "drip.com", "getdrip.com", "activehosted.com",
    "acems1.com", "lt.emlnk.com", "emlnk1.com", "intercom-mail.com", "via.intercom.io",
    "freshmarketer.com", "zohoinsights.com", "maillist-manage.com", "omnisend.com", "omnisnippet1.com",
    "returnpath.net", "newsletter-tracking", "trackingmore.com", "tracking.tldrnewsletter.com",
    "click.e.", "links.e.", "t.e.", "open.e.",
];

/// Path fragments that give away an open-tracking pixel even on a first-party host.
pub const PIXEL_PATH_HINTS: &[&str] = &[
    "/wf/open", "/open.aspx", "/open?", "/o.gif", "/track/open", "/trk/open", "/e/o/", "/o/ey",
    "/pixel.gif", "/pixel.png", "/pixel?", "/beacon", "/emailopen", "/email_open", "/open.php",
    "/t.gif", "/track.gif", "/tracking/open", "/ss/o/", "/q/open", "/imp?", "/e2t/o", "/open/v",
    "/api/track/v2/open", "/mo/", "/__ptq.gif", "/spacer.gif?", "/1x1.gif?", "/blank.gif?",
];

/// Path fragments typical of click-tracking redirects.
pub const CLICK_PATH_HINTS: &[&str] = &[
    "/ls/click", "/wf/click", "/track/click", "/trk/click", "/e/c/", "/c/ey", "/click?", "/click.aspx",
    "/ss/c/", "/q/click", "/e2t/c", "/api/track/v2/click", "/CL0/", "/f/a/", "/lnk/", "/redirect?",
];

fn host_list_match(host: &str, path: &str) -> bool {
    TRACKER_HOSTS.iter().any(|entry| {
        if let Some((h, p)) = entry.split_once('/') {
            (host == h || host.ends_with(&format!(".{h}"))) && path.starts_with(&format!("/{p}"))
        } else if entry.ends_with('.') {
            // prefix style entries such as "click.e." => click.e.example.com
            host.starts_with(entry)
        } else {
            host == *entry || host.ends_with(&format!(".{entry}"))
        }
    })
}

pub fn is_tracker_host(host: &str, path: &str) -> bool {
    host_list_match(&host.to_ascii_lowercase(), path)
}

pub fn looks_like_pixel_url(host: &str, path_and_query: &str) -> bool {
    let p = path_and_query.to_ascii_lowercase();
    is_tracker_host(host, &p) || PIXEL_PATH_HINTS.iter().any(|h| p.contains(h))
}

pub fn looks_like_click_tracker(host: &str, path_and_query: &str) -> bool {
    let h = host.to_ascii_lowercase();
    if is_tracker_host(&h, path_and_query) {
        return true;
    }
    let first = h.split('.').next().unwrap_or("");
    let tracking_sub = matches!(
        first,
        "click" | "clicks" | "links" | "link" | "trk" | "track" | "tracking" | "email" | "e" | "t" | "go" | "r" | "url" | "ablink" | "elink" | "lnk"
    ) || first.starts_with("click.") || first.starts_with("url");
    let lower = path_and_query.to_ascii_lowercase();
    let pathy = CLICK_PATH_HINTS.iter().any(|c| lower.contains(&c.to_ascii_lowercase()));
    // A tracking-looking subdomain is only a hint; require the opaque path as well.
    pathy || (tracking_sub && has_opaque_token(path_and_query))
}

/// Long random-looking path segments are what a click-tracker URL looks like.
fn has_opaque_token(path: &str) -> bool {
    path.split(['/', '?', '&', '='])
        .any(|seg| seg.len() >= 40 && seg.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').count() * 10 >= seg.len() * 9)
}
