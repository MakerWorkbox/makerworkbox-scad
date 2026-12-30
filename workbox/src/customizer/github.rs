//! Resolve public GitHub links on request. Download only from an immutable commit.
use customizer_runtime::{Document, Overrides, dependencies};
use eframe::egui;
use std::{
    collections::{BTreeMap, VecDeque},
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

type Files = BTreeMap<String, Vec<u8>>;
pub type Opened = (Document, Overrides);
const LIMIT: usize = 50 * 1024 * 1024;

/// Clean up a link pasted from the browser. Keep stored origins strict.
pub(super) fn pasted(link: &str) -> Result<std::borrow::Cow<'_, str>, String> {
    let link = link.trim().split(['?', '#']).next().unwrap_or_default();
    let file = link
        .strip_prefix("https://github.com/")
        .and_then(|s| s.splitn(5, '/').nth(4))
        .ok_or("Paste a public GitHub link to a .scad file.")?;
    let decoded = percent_encoding::percent_decode_str(file)
        .decode_utf8()
        .map_err(|_| "The file path isn't valid UTF-8.")?;
    if decoded.chars().any(char::is_control)
        || decoded.matches('/').count() != file.matches('/').count()
    {
        return Err("Use a GitHub file link with a valid path.".into());
    }
    let cleaned = if decoded == file {
        std::borrow::Cow::Borrowed(link)
    } else {
        std::borrow::Cow::Owned(format!("{}{}", &link[..link.len() - file.len()], decoded))
    };
    reference(&cleaned)?;
    Ok(cleaned)
}

pub(super) fn parts(url: &str) -> Result<(String, &str), String> {
    let invalid = "Paste a GitHub file link with a full 40-character commit ID. Press Y on GitHub to create a permanent link.";
    let mut it = url
        .strip_prefix("https://github.com/")
        .ok_or(invalid)?
        .splitn(5, '/');
    let owner = it.next().ok_or(invalid)?;
    let repo = it.next().ok_or(invalid)?;
    let kind = it.next().ok_or(invalid)?;
    let revision = it.next().ok_or(invalid)?;
    let entry = it.next().ok_or(invalid)?;
    if url.len() > 2048
        || kind != "blob"
        || revision.len() != 40
        || !revision.bytes().all(|b| b.is_ascii_hexdigit())
        || [owner, repo].iter().any(|s| {
            s.is_empty()
                || s.starts_with('.')
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        })
        || entry.contains(['?', '#', '%', '\\'])
        || !entry.to_ascii_lowercase().ends_with(".scad")
    {
        return Err(invalid.into());
    }
    dependencies(entry, &[])?;
    Ok((
        format!("https://raw.githubusercontent.com/{owner}/{repo}/{revision}"),
        entry,
    ))
}

// Accept a public branch or tag only to look up its immutable commit. The
// model downloader and project format still require a complete commit ID.
pub(super) fn reference(url: &str) -> Result<(&str, &str, &str), String> {
    let invalid = "Paste a public GitHub .scad file link. For a branch with a slash, press Y on GitHub and copy the permanent link.";
    let (project, rest) = url
        .strip_prefix("https://github.com/")
        .and_then(|s| s.split_once("/blob/"))
        .ok_or(invalid)?;
    let (revision, entry) = rest.split_once('/').ok_or(invalid)?;
    if url.len() > 2048
        || project.split('/').count() != 2
        || revision.is_empty()
        || revision.starts_with('.')
        || revision.contains("..")
        || !revision
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err(invalid.into());
    }
    parts(&format!(
        "https://github.com/{project}/blob/{}/{entry}",
        "0".repeat(40)
    ))
    .map_err(|_| invalid)?;
    Ok((project, revision, entry))
}

pub(super) fn can_resolve(url: &str) -> bool {
    reference(url).is_ok() && parts(url).is_err()
}

fn resolve(url: &str) -> Result<String, String> {
    let (project, revision, entry) = reference(url)?;
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .user_agent("MakerWorkbox-Desktop")
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let mut response = agent
        .get(format!(
            "https://api.github.com/repos/{project}/commits/{revision}"
        ))
        .header("Accept", "application/vnd.github.sha")
        .call()
        .map_err(|error| match error {
            ureq::Error::StatusCode(404 | 422) => {
                "GitHub couldn't find this public repository, branch or tag."
            }
            ureq::Error::StatusCode(403 | 429) => {
                "GitHub limited this request. Try again later or use a permanent link."
            }
            _ => "Couldn't reach GitHub. Check your connection or open a local copy.",
        })?;
    let mut commit = String::new();
    response
        .body_mut()
        .as_reader()
        .take(64)
        .read_to_string(&mut commit)
        .map_err(|e| e.to_string())?;
    let commit = commit.trim();
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(
            "GitHub didn't return a full commit ID. Copy the permanent link and try again.".into(),
        );
    }
    let pinned = format!("https://github.com/{project}/blob/{commit}/{entry}");
    parts(&pinned)?;
    Ok(pinned)
}

pub(super) fn resolve_async(
    ctx: egui::Context,
    url: String,
) -> Result<mpsc::Receiver<Result<String, String>>, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("github-revision".into())
        .spawn(move || {
            let _ = tx.send(resolve(&url));
            ctx.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(rx)
}

fn acquire(
    entry: &str,
    mut fetch: impl FnMut(&str, usize) -> Result<Vec<u8>, String>,
) -> Result<Files, String> {
    let mut pending = VecDeque::from([(entry.to_string(), 0)]);
    let mut files = Files::new();
    let mut remaining = LIMIT;
    while let Some((path, depth)) = pending.pop_front() {
        if files.contains_key(&path) {
            continue;
        }
        if files.len() >= 500 || depth > 32 {
            return Err("Model exceeds 500 files or 32 dependency levels.".into());
        }
        let data = fetch(&path, remaining).map_err(|e| format!("{path} · {e}"))?;
        remaining = remaining
            .checked_sub(data.len())
            .ok_or("Model exceeds 50 MiB.")?;
        for child in dependencies(&path, &data)? {
            if !files.contains_key(&child) && !pending.iter().any(|(p, _)| p == &child) {
                if pending.len() + files.len() >= 500 {
                    return Err("Too many dependencies.".into());
                }
                pending.push_back((child, depth + 1));
            }
        }
        files.insert(path, data);
    }
    Ok(files)
}

fn download(url: &str, saved: Option<&str>, stop: &AtomicBool) -> Result<Opened, String> {
    let (base, entry) = parts(url)?;
    let start = Instant::now();
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .new_agent();
    let files = acquire(entry, |path, remaining| {
        if stop.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(75) {
            return Err("Download stopped.".into());
        }
        let mut encoded = String::new();
        for c in path.bytes() {
            if c.is_ascii_alphanumeric() || b"/-._~".contains(&c) {
                encoded.push(c as char);
            } else {
                use std::fmt::Write;
                write!(encoded, "%{c:02X}").unwrap();
            }
        }
        let mut response = agent.get(format!("{base}/{encoded}")).call().map_err(|e| {
            format!("Could not download this revision. Open a local copy instead. {e}")
        })?;
        if response.status().as_u16() != 200 {
            return Err("Expected a direct file response.".into());
        }
        let mut data = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(remaining as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        Ok(data)
    })?;
    if stop.load(Ordering::Acquire) {
        return Err("Download cancelled.".into());
    }
    if let Some(saved) = saved {
        let opened = Document::reopen_files(files, saved)?;
        if opened.0.entry() != entry {
            return Err("Entry does not match the source link.".into());
        }
        Ok(opened)
    } else {
        Ok((Document::from_files(entry, files)?, Overrides::new()))
    }
}

pub struct Download {
    pub url: String,
    stop: Arc<AtomicBool>,
    pub result: mpsc::Receiver<Result<Opened, String>>,
}
impl Download {
    pub fn start(ctx: &egui::Context, url: String, saved: Option<String>) -> Result<Self, String> {
        parts(&url)?;
        let (tx, result) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let task = Self {
            url: url.clone(),
            stop: stop.clone(),
            result,
        };
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("customizer-download".into())
            .spawn(move || {
                let _ = tx.send(download(&url, saved.as_deref(), &stop));
                ctx.request_repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(task)
    }
}
impl Drop for Download {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://github.com/MakerWorkbox/makerworkbox-scad/blob/779ee74e78acd800900d58c4691e2430d297b1ec/app/examples/files/parts-box.scad";
    #[test]
    fn resolve_public_refs_but_keep_saved_links_immutable() {
        let branch = URL.replace("779ee74e78acd800900d58c4691e2430d297b1ec", "main");
        assert!(can_resolve(&branch));
        assert!(can_resolve(&branch.replace("main", "v0.1.3")));
        assert!(!can_resolve(URL));
        assert!(!can_resolve(&branch.replace("main", "..")));
        assert!(!can_resolve(
            &branch.replace("github.com", "unrelated.invalid")
        ));
        assert!(!can_resolve(&branch.replace("app/", "../")));
        assert!(!can_resolve(&branch.replace("/blob/", "/nested/blob/")));
        assert!(parts(&branch).is_err());
    }

    #[test]
    #[ignore = "explicit public GitHub branch resolution"]
    fn public_model_branch() {
        let url =
            resolve(&URL.replace("779ee74e78acd800900d58c4691e2430d297b1ec", "main")).unwrap();
        assert_eq!(parts(&url).unwrap().1, parts(URL).unwrap().1);
    }

    #[test]
    fn pasted_browser_urls_keep_the_path_but_drop_view_options() {
        for link in [
            URL.to_owned(),
            URL.replace("779ee74e78acd800900d58c4691e2430d297b1ec", "main"),
        ] {
            let link = link.replace("parts-box", "My%20Box");
            let clean = pasted(&format!("{link}?plain=1#L10")).unwrap().into_owned();
            assert_eq!(
                reference(&clean).unwrap().2,
                "app/examples/files/My Box.scad"
            );
            assert!(pasted(&link.replace("app/", "%2e%2e/")).is_err());
            assert!(pasted(&link.replace("app/", "%252e%252e/")).is_err());
            assert!(pasted(&link.replace("app/", "app%2f")).is_err());
        }
    }
    #[test]
    fn only_immutable_links() {
        assert!(parts(URL).is_ok());
        for bad in [
            URL.replace("github.com", "localhost"),
            URL.replace("github.com", "token@github.com"),
            URL.replace("779ee74e78acd800900d58c4691e2430d297b1ec", "main"),
            URL.replace("app/", "../"),
            URL.replace("app/", "%2e%2e/"),
            URL.replace("app/", "?x="),
        ] {
            assert!(parts(&bad).is_err());
        }
    }
    #[test]
    fn nested_downloads_once() {
        let mut seen = Vec::new();
        let files = acquire("main.scad", |p, _| {
            seen.push(p.to_owned());
            Ok(match p {
                "main.scad" => b"include <lib/a.scad> use <lib/a.scad>".to_vec(),
                "lib/a.scad" => b"include <b.scad>".to_vec(),
                "lib/b.scad" => b"cube(1);".to_vec(),
                _ => panic!(),
            })
        })
        .unwrap();
        assert_eq!(seen, ["main.scad", "lib/a.scad", "lib/b.scad"]);
        assert_eq!(files.len(), 3);
    }
    #[test]
    #[ignore = "explicit public GitHub acquisition"]
    fn pinned_parts_box() {
        let stop = AtomicBool::new(false);
        let (d, mut v) = download(URL, None, &stop).unwrap();
        v.insert("width".into(), customizer_runtime::Literal::Number(72.));
        let saved = d.save(&v).unwrap();
        d.render(&v, true, &|| false).unwrap();
        let (again, values) = download(URL, Some(&saved), &stop).unwrap();
        assert_eq!(d.lock(), again.lock());
        assert_eq!(values, v);
        let rendered = again.render(&values, false, &|| false).unwrap();
        let bytes = customizer_runtime::export(&rendered, scad_engine::Format::ThreeMf).unwrap();
        assert!(bytes.starts_with(b"PK"));
        println!(
            "{} controls, {} bytes",
            again.parameters().len(),
            bytes.len()
        );
    }
}
