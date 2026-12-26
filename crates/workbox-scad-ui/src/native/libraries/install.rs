//! Prepare a complete library away from the search path, then publish the directory.
use super::*;
use std::{
    collections::HashSet,
    io::{Cursor, Read},
};
const LIMIT: u64 = 100 * 1024 * 1024;
const TOO_BIG: &str = "Choose a library under 100 MB with at most 2,000 supported files.";
const EXISTS: &str = "This library already exists. Choose a different folder name.";

pub(super) enum Source {
    Zip(PathBuf),
    Github(String, String),
    Catalog(String),
}

use crate::native::component;
pub(super) fn valid_folder(name: &str) -> bool {
    component(name)
        && !name.starts_with('.')
        && name.trim() == name
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-. ".contains(c))
}
pub(super) fn repository(input: &str) -> Result<String, String> {
    let s = input.trim().trim_end_matches('/');
    let s = s.strip_prefix("https://github.com/").unwrap_or(s);
    let s = s.strip_suffix(".git").unwrap_or(s);
    if let Some((owner, repo)) = s.split_once('/')
        && !owner.is_empty()
        && !repo.trim_matches('.').is_empty()
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
        && repo.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
    {
        return Ok(s.into());
    }
    Err("Enter a public GitHub repository URL or owner/repository.".into())
}

fn bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err(TOO_BIG.into());
    }
    Ok(bytes)
}

fn get(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    let mut response = agent.get(url).call().map_err(|e| format!("Download failed. {e}"))?;
    if !response.status().is_success() {
        return Err(format!("Download failed ({}).", response.status()));
    }
    bounded(response.body_mut().as_reader(), LIMIT)
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn download(source: Source) -> Result<(Vec<u8>, bool), String> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(90)))
        .user_agent("MakerWorkbox-Desktop")
        .build()
        .new_agent();
    let (repo, revision, catalog) = match source {
        Source::Zip(path) => return Ok((bounded(fs::File::open(path).map_err(|e| e.to_string())?, LIMIT)?, false)),
        Source::Github(input, revision) => (repository(&input)?, revision.trim().to_owned(), false),
        Source::Catalog(repo) => {
            let bytes = get(&agent, &format!("https://data.jsdelivr.com/v1/packages/gh/{repo}/resolved"))?;
            let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            (repo, json["version"].as_str().unwrap_or("HEAD").into(), true)
        }
    };
    let revision = if revision.is_empty() { "HEAD" } else { revision.as_str() };
    if matches!(revision, "." | "..") {
        return Err("Enter a branch, tag, or commit.".into());
    }
    let bytes = get(&agent, &format!("https://api.github.com/repos/{repo}/commits/{}", encode(revision)))?;
    let json: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let sha = json["sha"]
        .as_str()
        .filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("GitHub could not resolve that revision.")?;
    let bytes = get(&agent, &format!("https://codeload.github.com/{repo}/zip/{sha}"))?;
    Ok((bytes, catalog))
}

pub(super) fn install(root: &Path, name: &str, source: Source, progress: impl Fn(String)) -> Result<(), String> {
    if !valid_folder(name) {
        return Err("Use letters, numbers, spaces, underscores, dots, or dashes for the folder name.".into());
    }
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let available = || -> Result<(), String> {
        for e in fs::read_dir(root).map_err(|e| e.to_string())? {
            if e.map_err(|e| e.to_string())?.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                return Err(EXISTS.into());
            }
        }
        Ok(())
    };
    available()?;
    progress("Reading library…".into());
    let (bytes, catalog) = download(source)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if zip.len() > 50000 {
        return Err(TOO_BIG.into());
    }
    let mut selected = Vec::new();
    let mut total = 0u64;
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|e| e.to_string())?;
        if !file.is_file() || file.is_symlink() {
            continue;
        }
        let path = file.name().map_err(|e| e.to_string())?.into_owned();
        if !matches!(
            path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str(),
            "scad"
                | "svg"
                | "stl"
                | "dxf"
                | "otf"
                | "ttf"
                | "off"
                | "obj"
                | "amf"
                | "3mf"
                | "dat"
                | "csv"
                | "txt"
                | "json"
                | "png"
        ) {
            continue;
        }
        // GitHub archives have a single repository wrapper directory.
        if catalog
            && matches!(
                path.split('/').nth(1).unwrap_or("").to_ascii_lowercase().as_str(),
                "docs" | "examples" | "tests" | "scripts" | "tutorials" | "images"
            )
        {
            continue;
        }
        if file.enclosed_name().is_none() || !path.split('/').all(component) {
            return Err(format!("Unsupported path in ZIP file. {path}"));
        }
        total = total.saturating_add(file.size());
        if total > LIMIT || selected.len() >= 2000 {
            return Err(TOO_BIG.into());
        }
        selected.push((i, path));
    }
    let prefix = selected
        .first()
        .and_then(|(_, n)| n.split_once('/'))
        .map(|(p, _)| format!("{p}/"))
        .filter(|p| selected.iter().all(|(_, n)| n.starts_with(p)))
        .unwrap_or_default();
    let temp = tempfile::Builder::new().prefix(".install-").tempdir_in(root).map_err(|e| e.to_string())?;
    let mut seen = HashSet::new();
    let mut remaining = LIMIT;
    let mut scad = false;
    for (done, (i, path)) in selected.iter().enumerate() {
        let relative = &path[prefix.len()..];
        if !seen.insert(relative.to_lowercase()) {
            return Err(format!("Duplicate file in ZIP file. {relative}"));
        }
        let data = bounded(zip.by_index(*i).map_err(|e| e.to_string())?, remaining)?;
        remaining -= data.len() as u64;
        let dest = temp.path().join(relative);
        fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::File::create_new(&dest).and_then(|mut f| f.write_all(&data)).map_err(|e| e.to_string())?;
        scad |= relative.to_ascii_lowercase().ends_with(".scad");
        progress(format!("{} of {} files", done + 1, selected.len()));
    }
    if !scad {
        return Err("The library has no SCAD files.".into());
    }
    fs::write(temp.path().join(MARKER), b"1").map_err(|e| e.to_string())?;
    available()?;
    fs::rename(temp.path(), root.join(name)).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn zip(dir: &Path, names: &[(&str, &str)]) -> Source {
        let path = dir.join("fixture.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for &(name, data) in names {
            writer.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(data.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        Source::Zip(path)
    }
    fn run(root: &Path, ws: &mut Workspace) -> Result<f64, String> {
        let mut job = ws.job(Default::default());
        job.libraries = Some(root.to_owned());
        let model = build(&mut Service::default(), job, &|| false)?;
        let Geometry::Solid(mesh) = model.geometry.as_ref() else { panic!() };
        Ok(mesh.volume())
    }
    #[test]
    fn library_resolution_includes_scratch_nested_and_local_files() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let root = dir.join("libraries");
        let source = zip(
            dir,
            &[
                ("sample-main/size.scad", "include <parts/part.scad>"),
                ("sample-main/parts/part.scad", "module part(){cube(3);}"),
            ],
        );
        install(&root, "Sample", source, |_| {}).unwrap();
        assert_eq!(installed(&root), ["Sample"]);
        let text = "include <Sample/size.scad>\npart();";
        let mut scratch = Workspace::scratch(text.into());
        assert!((run(&root, &mut scratch).unwrap() - 27.).abs() < 1e-6);
        let project = tempfile::tempdir().unwrap();
        fs::write(project.path().join("main.scad"), text).unwrap();
        let mut ws = Workspace::open(project.path(), None).unwrap();
        assert!((run(&root, &mut ws).unwrap() - 27.).abs() < 1e-6);
        fs::create_dir(project.path().join("Sample")).unwrap();
        fs::write(project.path().join("Sample/size.scad"), "module part(){cube(2);}").unwrap();
        assert!((run(&root, &mut ws).unwrap() - 8.).abs() < 1e-6);
        let duplicate = zip(dir, &[("other.scad", "cube(4);")]);
        assert!(install(&root, "sample", duplicate, |_| {}).is_err());
        remove(&root, "Sample").unwrap();
        assert!(installed(&root).is_empty());
        assert!(run(&root, &mut scratch).is_err());
        assert!((run(&root, &mut ws).unwrap() - 8.).abs() < 1e-6);
    }
    #[test]
    fn invalid_archives_leave_no_partial_installations() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("libraries");
        for names in [
            vec![("../oops.scad", "")],
            vec![("safe.scad", ""), ("A/x.scad", ""), ("a/X.scad", "")],
            vec![("lib/NUL.scad", "")],
            vec![("readme.txt", "")],
            vec![("a\\b.scad", "")],
            vec![("data:stream.scad", "")],
        ] {
            let source = zip(dir.path(), &names);
            assert!(install(&root, "example", source, |_| {}).is_err(), "{names:?}");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        fs::create_dir(root.join("unmanaged")).unwrap();
        assert!(remove(&root, "unmanaged").is_err());
        assert!(root.join("unmanaged").is_dir());
        assert!(bounded(Cursor::new([0; 10]), 9).is_err());
    }
    #[test]
    fn github_and_folder_inputs_are_checked() {
        assert_eq!(repository(" https://github.com/Test/parts.git/ ").unwrap(), "Test/parts");
        for bad in ["http://example.com/lib", "/repo", "org/..", "a/b/c", "org/repo?foo"] {
            assert!(repository(bad).is_err());
        }
        for bad in ["..", ".git", "name.", "aux", "com1.test", "a/b", "a\\b", "a:b", "lib "] {
            assert!(!valid_folder(bad));
        }
        assert_eq!(encode("feature/control #1"), "feature%2Fcontrol%20%231");
    }
    #[test]
    #[ignore = "requires public jsDelivr and GitHub access"]
    fn public_catalog_to_temporary_storage() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path(), "threads-scad", Source::Catalog("rcolyer/threads-scad".into()), |_| {}).unwrap();
        assert!(dir.path().join("threads-scad/threads.scad").is_file());
    }
}
