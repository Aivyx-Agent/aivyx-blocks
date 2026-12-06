//! Bindings: which tools (and optionally which hosts, URL prefixes, paths or
//! commands) a secret may be sent to.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Where a tool call is aimed, as its tool reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretTarget {
    Url(String),
    Host(String),
    Path(PathBuf),
    Command(String),
}

impl std::fmt::Display for SecretTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SecretTarget::Url(u) => write!(f, "URL {u}"),
            SecretTarget::Host(h) => write!(f, "host {h}"),
            SecretTarget::Path(p) => write!(f, "path {}", p.display()),
            SecretTarget::Command(c) => write!(f, "command {c}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BindingError {
    #[error("a binding needs at least one tool")]
    NoTools,
    #[error("tool pattern `{0}`: use an exact name or one trailing `*` after a prefix")]
    BadToolPattern(String),
    #[error("URL prefix `{0}` is not an absolute http(s) URL")]
    BadUrlPrefix(String),
    #[error("URL prefix `{0}` can never match: {1}")]
    UnmatchableUrlPrefix(String, &'static str),
    #[error("path pattern `{0}`: {1}")]
    BadPath(String, String),
    #[error("empty entry in `{0}`")]
    Empty(&'static str),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub url_prefixes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

impl Binding {
    pub fn validate(&self) -> Result<(), BindingError> {
        if self.tools.is_empty() {
            return Err(BindingError::NoTools);
        }
        for t in &self.tools {
            let stem = t.strip_suffix('*').unwrap_or(t);
            if stem.is_empty() || stem.contains('*') || t.trim() != t {
                return Err(BindingError::BadToolPattern(t.clone()));
            }
        }
        for (list, what) in [(&self.hosts, "hosts"), (&self.commands, "commands")] {
            if list.iter().any(|s| s.trim().is_empty()) {
                return Err(BindingError::Empty(what));
            }
        }
        for u in &self.url_prefixes {
            match url::Url::parse(u) {
                Ok(p) if matches!(p.scheme(), "http" | "https") && p.host_str().is_some() => {
                    if has_userinfo(&p) {
                        return Err(BindingError::UnmatchableUrlPrefix(
                            u.clone(),
                            "it has userinfo, and URLs with userinfo never match",
                        ));
                    }
                    let raw_path = u.splitn(4, '/').nth(3).unwrap_or("");
                    let raw_path = raw_path.split(['?', '#']).next().unwrap_or("");
                    let dotted = raw_path.split('/').any(|seg| {
                        let d = seg.replace("%2e", ".").replace("%2E", ".");
                        d == "." || d == ".."
                    });
                    if dotted || decoded_path(p.path()).is_none() {
                        return Err(BindingError::UnmatchableUrlPrefix(
                            u.clone(),
                            "its path has an encoded `/` or `\\`, or a `.`/`..` segment; bind with `hosts` instead",
                        ));
                    }
                }
                _ => return Err(BindingError::BadUrlPrefix(u.clone())),
            }
        }
        for p in &self.paths {
            glob(p).map_err(|e| BindingError::BadPath(p.clone(), e.to_string()))?;
        }
        Ok(())
    }

    pub fn allows_tool(&self, tool: &str) -> bool {
        self.tools.iter().any(|t| match t.strip_suffix('*') {
            // An empty stem (`*` alone) never matches: it would allow every tool.
            Some("") => false,
            Some(prefix) => tool.starts_with(prefix),
            None => t == tool,
        })
    }

    pub fn has_narrowing(&self) -> bool {
        !(self.hosts.is_empty()
            && self.url_prefixes.is_empty()
            && self.paths.is_empty()
            && self.commands.is_empty())
    }

    /// True when `target` satisfies every narrowing list (or there are none).
    pub fn allows_target(&self, target: Option<&SecretTarget>) -> bool {
        if !self.has_narrowing() {
            return true;
        }
        let Some(target) = target else { return false };
        (self.hosts.is_empty() || self.hosts.iter().any(|h| host_matches(h, target)))
            && (self.url_prefixes.is_empty()
                || self
                    .url_prefixes
                    .iter()
                    .any(|p| url_prefix_matches(p, target)))
            && (self.paths.is_empty() || self.paths.iter().any(|p| path_matches(p, target)))
            && (self.commands.is_empty()
                || matches!(target, SecretTarget::Command(c) if self.commands.contains(c)))
    }
}

fn norm_host(h: &str) -> String {
    let h = h.trim_start_matches('[').trim_end_matches(']');
    // One trailing dot only: `a.` is `a`, but `a..` stays `a.` and `.` stays `.`.
    let h = match h.strip_suffix('.') {
        Some(rest) if !rest.is_empty() => rest,
        _ => h,
    };
    h.to_ascii_lowercase()
}

/// Whether a URL carries userinfo (`user@`, `user:pass@`, `:pass@`).
fn has_userinfo(u: &url::Url) -> bool {
    !u.username().is_empty() || u.password().is_some()
}

/// The path part decoded for comparison, or `None` when it can't be trusted:
/// an encoded `/` or `\`, or a `.`/`..` segment once decoded (up to twice, so
/// `%252e` is caught too).
fn decoded_path(path: &str) -> Option<String> {
    use percent_encoding::percent_decode_str;
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2f") || lower.contains("%5c") {
        return None;
    }
    let once = percent_decode_str(path).decode_utf8().ok()?.into_owned();
    let twice = percent_decode_str(&once).decode_utf8().ok()?.into_owned();
    for d in [&once, &twice] {
        if d.contains('\\') || d.split('/').any(|seg| seg == ".." || seg == ".") {
            return None;
        }
    }
    Some(once)
}

fn host_matches(allowed: &str, target: &SecretTarget) -> bool {
    let got = match target {
        SecretTarget::Host(h) => norm_host(h),
        SecretTarget::Url(u) => match url::Url::parse(u)
            .ok()
            .filter(|u| !has_userinfo(u))
            .and_then(|u| u.host_str().map(norm_host))
        {
            Some(h) => h,
            None => return false,
        },
        _ => return false,
    };
    got == norm_host(allowed)
}

fn url_prefix_matches(prefix: &str, target: &SecretTarget) -> bool {
    let SecretTarget::Url(u) = target else {
        return false;
    };
    let (Ok(p), Ok(t)) = (url::Url::parse(prefix), url::Url::parse(u)) else {
        return false;
    };
    if p.scheme() != t.scheme()
        || p.host_str().map(norm_host) != t.host_str().map(norm_host)
        || p.port_or_known_default() != t.port_or_known_default()
        || has_userinfo(&t)
        || has_userinfo(&p)
    {
        return false;
    }
    let (Some(pp), Some(tp)) = (decoded_path(p.path()), decoded_path(t.path())) else {
        return false;
    };
    let (pp, tp) = (pp.as_str(), tp.as_str());
    tp == pp
        || (tp.starts_with(pp) && (pp.ends_with('/') || tp.as_bytes().get(pp.len()) == Some(&b'/')))
}

/// Path globs are segment-aware: `*` stays within one segment, `**` spans folders.
fn glob(pattern: &str) -> Result<globset::Glob, globset::Error> {
    globset::GlobBuilder::new(pattern)
        .literal_separator(true)
        .build()
}

/// A target path is refused unless it is absolute and has no `.` or `..`
/// segment; callers must pass canonical paths.
fn is_canonical(p: &std::path::Path) -> bool {
    use std::path::Component;
    p.is_absolute()
        && p.components()
            .all(|c| !matches!(c, Component::ParentDir | Component::CurDir))
        // `components()` drops interior `.` segments, so check the raw text too.
        && !p.to_string_lossy().split('/').any(|seg| seg == "." || seg == "..")
}

fn path_matches(pattern: &str, target: &SecretTarget) -> bool {
    let SecretTarget::Path(p) = target else {
        return false;
    };
    if !is_canonical(p) {
        return false;
    }
    glob(pattern)
        .map(|g| g.compile_matcher().is_match(p))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn b(tools: &[&str]) -> Binding {
        Binding {
            tools: tools.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn tool_patterns_are_exact_or_trailing_star() {
        let b = b(&["ssh.exec", "kvm.*"]);
        assert!(
            b.allows_tool("ssh.exec") && b.allows_tool("kvm.snapshot") && b.allows_tool("kvm.")
        );
        assert!(
            !b.allows_tool("ssh.exec2") && !b.allows_tool("web.fetch") && !b.allows_tool("kvm")
        );
    }

    #[test]
    fn validate_refuses_empty_tools_and_bad_patterns() {
        assert!(b(&[]).validate().is_err());
        assert!(b(&["*"]).validate().is_err());
        assert!(b(&["a*b"]).validate().is_err());
        assert!(b(&["kvm.*"]).validate().is_ok());
        let mut x = b(&["web.fetch"]);
        x.url_prefixes = vec!["not a url".into()];
        assert!(x.validate().is_err());
        let mut y = b(&["fs.read"]);
        y.paths = vec!["/etc/[".into()];
        assert!(y.validate().is_err());
    }

    #[test]
    fn no_narrowing_allows_any_target() {
        let x = b(&["t"]);
        assert!(x.allows_target(None));
        assert!(x.allows_target(Some(&SecretTarget::Url("https://evil.example/".into()))));
    }

    #[test]
    fn narrowing_needs_a_target() {
        let mut x = b(&["t"]);
        x.hosts = vec!["192.168.8.201".into()];
        assert!(!x.allows_target(None));
    }

    #[test]
    fn hosts_match_url_and_host_targets() {
        let mut x = b(&["t"]);
        x.hosts = vec!["Box.Lan".into(), "::1".into()];
        assert!(x.allows_target(Some(&SecretTarget::Url("https://box.lan:8443/api".into()))));
        assert!(x.allows_target(Some(&SecretTarget::Host("box.lan".into()))));
        assert!(x.allows_target(Some(&SecretTarget::Url("http://[::1]/".into()))));
        assert!(!x.allows_target(Some(&SecretTarget::Url("https://box.lan.evil.com/".into()))));
        assert!(!x.allows_target(Some(&SecretTarget::Path(PathBuf::from("/x")))));
    }

    #[test]
    fn url_prefixes_are_origin_aware() {
        let mut x = b(&["web.fetch"]);
        x.url_prefixes = vec!["https://example.com/api".into()];
        let ok = |u: &str| x.allows_target(Some(&SecretTarget::Url(u.into())));
        assert!(ok("https://example.com/api"));
        assert!(ok("https://example.com/api/v1?q=1"));
        assert!(ok("https://EXAMPLE.com:443/api/x"));
        assert!(!ok("https://example.com/apiary"));
        assert!(!ok("https://example.com.evil.com/api"));
        assert!(!ok("http://example.com/api"));
        assert!(!ok("https://example.com:8443/api"));
        assert!(!ok("https://user@evil.com/api"));
    }

    #[test]
    fn percent_encoded_traversal_does_not_match_a_prefix() {
        let mut x = b(&["web.fetch"]);
        x.url_prefixes = vec!["https://example.com/api/".into()];
        let ok = |u: &str| x.allows_target(Some(&SecretTarget::Url(u.into())));
        assert!(ok("https://example.com/api/v1"));
        assert!(ok("https://example.com/api/a%20b"));
        for u in [
            "https://example.com/api/%2e%2e/admin",
            "https://example.com/api/%2E%2E/admin",
            "https://example.com/api/.%2e/admin",
            "https://example.com/api/%252e%252e/admin",
            "https://example.com/api/..%2fadmin",
            "https://example.com/api/..%2Fadmin",
            "https://example.com/api/..%5cadmin",
            "https://example.com/api/..%5Cadmin",
            "https://example.com/api/a%2fb",
            "https://example.com/api/a%5Cb",
            "https://example.com/api%2f..%2fadmin",
        ] {
            assert!(!ok(u), "{u}");
        }
    }

    #[test]
    fn hosts_ignore_a_trailing_dot_and_case_and_refuse_userinfo() {
        let mut x = b(&["t"]);
        x.hosts = vec!["Box.Lan.".into()];
        let ok = |x: &Binding, t: SecretTarget| x.allows_target(Some(&t));
        assert!(ok(&x, SecretTarget::Host("BOX.lan".into())));
        assert!(ok(&x, SecretTarget::Host("box.lan.".into())));
        assert!(ok(&x, SecretTarget::Url("https://box.lan./x".into())));
        assert!(!ok(&x, SecretTarget::Url("https://user@box.lan/x".into())));
        assert!(!ok(&x, SecretTarget::Url("https://u:p@box.lan/x".into())));
        let mut y = b(&["t"]);
        y.url_prefixes = vec!["https://example.com/api".into()];
        assert!(ok(
            &y,
            SecretTarget::Url("https://example.com./api/x".into())
        ));
        assert!(!ok(
            &y,
            SecretTarget::Url("https://:p@example.com/api".into())
        ));
    }

    #[test]
    fn unmatchable_url_prefixes_are_refused_at_validate() {
        for u in [
            "https://user@example.com/api",
            "https://:pw@example.com/api",
            "https://gitlab.com/api/projects/grp%2Fproj",
            "https://example.com/a%5Cb",
            "https://example.com/a/%2E%2e/b",
            "https://example.com/a/../b",
            "https://example.com/a/./b",
        ] {
            let mut x = b(&["t"]);
            x.url_prefixes = vec![u.into()];
            assert!(
                matches!(x.validate(), Err(BindingError::UnmatchableUrlPrefix(..))),
                "{u}"
            );
        }
        let mut x = b(&["t"]);
        x.url_prefixes = vec!["https://example.com/a%20b/v1.2/".into()];
        assert!(x.validate().is_ok());
    }

    #[test]
    fn norm_host_strips_one_trailing_dot_only() {
        assert_eq!(norm_host("A.B."), "a.b");
        assert_eq!(norm_host("a.."), "a.");
        assert_eq!(norm_host("."), ".");
        assert_eq!(norm_host("[::1]"), "::1");
    }

    #[test]
    fn every_given_list_must_match() {
        let mut x = b(&["web.fetch"]);
        x.hosts = vec!["example.com".into()];
        x.url_prefixes = vec!["https://example.com/api/".into()];
        assert!(x.allows_target(Some(&SecretTarget::Url("https://example.com/api/a".into()))));
        assert!(!x.allows_target(Some(&SecretTarget::Url("https://example.com/other".into()))));
    }

    #[test]
    fn paths_and_commands() {
        let mut p = b(&["fs.write"]);
        p.paths = vec!["/srv/app/**".into()];
        assert!(p.allows_target(Some(&SecretTarget::Path("/srv/app/.env".into()))));
        assert!(!p.allows_target(Some(&SecretTarget::Path("/etc/passwd".into()))));
        let mut c = b(&["run_command"]);
        c.commands = vec!["deploy".into()];
        assert!(c.allows_target(Some(&SecretTarget::Command("deploy".into()))));
        assert!(!c.allows_target(Some(&SecretTarget::Command("test".into()))));
    }

    #[test]
    fn serde_skips_empty_lists() {
        let json = serde_json::to_string(&b(&["a"])).unwrap();
        assert_eq!(json, r#"{"tools":["a"]}"#);
        let back: Binding = serde_json::from_str(&json).unwrap();
        assert_eq!(back, b(&["a"]));
    }

    #[test]
    fn single_star_stays_within_one_segment() {
        let mut p = b(&["fs.read"]);
        p.paths = vec!["/srv/app/*".into()];
        assert!(p.allows_target(Some(&SecretTarget::Path("/srv/app/a".into()))));
        assert!(!p.allows_target(Some(&SecretTarget::Path("/srv/app/a/b".into()))));
    }

    #[test]
    fn double_star_spans_folders() {
        let mut p = b(&["fs.read"]);
        p.paths = vec!["/srv/app/**".into()];
        assert!(p.allows_target(Some(&SecretTarget::Path("/srv/app/a/b".into()))));
    }

    #[test]
    fn non_canonical_paths_are_refused() {
        let mut p = b(&["fs.read"]);
        p.paths = vec!["/srv/app/**".into()];
        let ok = |s: &str| p.allows_target(Some(&SecretTarget::Path(PathBuf::from(s))));
        assert!(!ok("/srv/app/../../etc/passwd"));
        assert!(!ok("/srv/app/x/../../../etc/shadow"));
        assert!(!ok("/srv/app/./a"));
        assert!(!ok("srv/app/a"));
    }

    #[test]
    fn empty_tool_stem_never_matches() {
        let x = b(&["*"]);
        assert!(!x.allows_tool("web.fetch"));
        assert!(!x.allows_tool("*"));
        assert!(!x.allows_tool(""));
    }
}
