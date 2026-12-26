//! Import into an unpublished folder and publish ZIPs only after the final directory is written.
use super::*;
use std::{
    collections::HashSet,
    fs::File,
    io::{self, Read},
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const LIMIT: u64 = 512 << 20;
const COUNT: usize = 20_000;
const LARGE: &str = "Choose a project with at most 20,000 files and 512 MiB of uncompressed data.";

fn copy(reader: impl Read, writer: &mut impl Write, left: &mut u64) -> Result<(), String> {
    let n = io::copy(&mut reader.take(*left + 1), writer).map_err(|e| e.to_string())?;
    *left = left.checked_sub(n).ok_or(LARGE)?;
    Ok(())
}

fn safe(name: &str) -> Result<(), String> {
    if !name.split('/').all(component) {
        return Err(format!("Unsupported project path '{name}'."));
    }
    Ok(())
}

fn unpack(input: File, folder: &Path) -> Result<Option<String>, String> {
    let mut zip = ZipArchive::new(input).map_err(|e| e.to_string())?;
    if zip.len() > COUNT * 2 {
        return Err(LARGE.into());
    }
    let mut entries = vec![];
    let mut total = 0u64;
    for i in 0..zip.len() {
        let f = zip.by_index(i).map_err(|e| e.to_string())?;
        if f.is_symlink() {
            return Err("Remove links from the project archive.".into());
        }
        if !f.is_file() {
            continue;
        }
        let name = f.name().map_err(|e| e.to_string())?.into_owned();
        if name.split('/').any(|p| matches!(p, "__MACOSX" | ".git" | ".DS_Store")) {
            continue;
        }
        safe(&name)?;
        if f.enclosed_name().is_none() {
            return Err("The archive contains an invalid path.".into());
        }
        total = total.saturating_add(f.size());
        if total > LIMIT || entries.len() >= COUNT {
            return Err(LARGE.into());
        }
        entries.push((i, name));
    }
    let wrapper = entries
        .first()
        .and_then(|(_, path)| path.split_once('/'))
        .map(|(top, _)| format!("{top}/"))
        .filter(|prefix| entries.iter().all(|(_, name)| name.starts_with(prefix)));
    let root = Project::new(folder).map_err(|e| e.to_string())?.with_markdown();
    let mut left = LIMIT;
    let mut names = HashSet::new();
    for (i, name) in entries {
        let relative = &name[wrapper.as_ref().map_or(0, String::len)..];
        let path = folder.join(relative);
        if root.relative(&path).is_none() {
            continue;
        }
        if !names.insert(relative.to_lowercase()) {
            return Err(format!("Duplicate file '{relative}'."));
        }
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut out = File::create_new(path).map_err(|e| e.to_string())?;
        copy(zip.by_index(i).map_err(|e| e.to_string())?, &mut out, &mut left)?;
    }
    Ok(wrapper.map(|p| p.trim_end_matches('/').to_owned()))
}

pub(super) struct Created {
    root: PathBuf,
    pub main: PathBuf,
}
impl Created {
    pub fn open(&self) -> Result<Workspace, String> {
        Workspace::open(&self.root, Some(&self.main))
    }
}
pub(super) enum Input {
    New(String),
    Import(PathBuf),
}
impl Input {
    pub fn create(self, parent: &Path) -> Result<Created, String> {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let stage = tempfile::Builder::new().prefix(".import-").tempdir_in(parent).map_err(|e| e.to_string())?;
        let folder = stage.path();
        let name = match self {
            Self::New(name) => {
                fs::write(folder.join("main.scad"), "cube([20, 30, 10]);\n").map_err(|e| e.to_string())?;
                if name.trim().is_empty() { "Untitled".into() } else { name.trim().to_owned() }
            }
            Self::Import(path) => {
                let leaf = path.file_name().and_then(|s| s.to_str()).ok_or("Choose a SCAD or ZIP file.")?;
                let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
                let file = File::open(&path).map_err(|e| e.to_string())?;
                if source(leaf) {
                    safe(leaf)?;
                    let mut out = File::create_new(folder.join(leaf)).map_err(|e| e.to_string())?;
                    let mut left = LIMIT;
                    copy(file, &mut out, &mut left)?;
                    stem
                } else if leaf.to_ascii_lowercase().ends_with(".zip") {
                    unpack(file, folder)?.unwrap_or(stem)
                } else {
                    return Err("Choose a SCAD or ZIP file.".into());
                }
            }
        };
        if !component(&name) || name.starts_with('.') {
            return Err("Choose a valid project folder name.".into());
        }
        let project = Project::new(folder).map_err(|e| e.to_string())?.with_markdown();
        let files = project.archive_files(COUNT)?;
        let main = files
            .iter()
            .filter(|n| source(n))
            .min_by_key(|n| n.contains('/'))
            .ok_or("The archive has no .scad files.")?;
        project.read(main)?;
        for n in 1..=1000 {
            let path = parent.join(if n == 1 { name.clone() } else { format!("{name} {n}") });
            if path.symlink_metadata().is_ok() {
                continue;
            }
            fs::rename(folder, &path).map_err(|e| e.to_string())?;
            return Ok(Created { main: path.join(main), root: path });
        }
        Err("Choose another project name.".into())
    }
}

pub(super) enum Export {
    Draft(String),
    Folder(Project, Vec<(String, String)>),
}
impl Workspace {
    pub(super) fn prepare_zip(&mut self) -> Result<Export, String> {
        let Some(project) = self.project.clone() else {
            return Ok(Export::Draft(self.current().editor.source().into()));
        };
        if self.docs.iter().any(|d| d.path.is_none() && d.dirty()) {
            return Err("Save the unnamed source before exporting this folder.".into());
        }
        self.save_all()?;
        let mut open = vec![];
        for d in &self.docs {
            if let Some(ref path) = d.path {
                open.push((project.relative(path).ok_or("Invalid project path.")?, d.saved.clone()));
            }
        }
        Ok(Export::Folder(project, open))
    }
}
impl Export {
    pub fn save(self, path: &Path) -> Result<(), String> {
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            return Err("Choose a .zip file.".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Choose a destination.")?)
            .map_err(|e| e.to_string())?;
        let mut zip = ZipWriter::new(temp.as_file_mut());
        let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let mut left = LIMIT;
        match self {
            Self::Draft(text) => {
                zip.start_file("main.scad", options).map_err(|e| e.to_string())?;
                copy(text.as_bytes(), &mut zip, &mut left)?;
            }
            Self::Folder(project, open) => {
                let files = project.archive_files(COUNT)?;
                if !files.iter().any(|s| source(s)) {
                    return Err("The project has no .scad files.".into());
                }
                for (name, saved) in &open {
                    if !files.contains(name) || project.read(name)? != *saved {
                        return Err(format!("'{name}' changed on disk. Reload it before exporting."));
                    }
                }
                let mut seen = HashSet::new();
                for name in files {
                    safe(&name)?;
                    if !seen.insert(name.to_lowercase()) {
                        return Err(format!("Duplicate project path '{name}'."));
                    }
                    zip.start_file(&name, options).map_err(|e| e.to_string())?;
                    if let Some((_, data)) = open.iter().find(|(n, _)| *n == name) {
                        copy(data.as_bytes(), &mut zip, &mut left)?;
                    } else {
                        copy(project.open_asset(&name)?, &mut zip, &mut left)?;
                    }
                }
            }
        }
        zip.finish().map_err(|e| e.to_string())?.sync_all().map_err(|e| e.to_string())?;
        temp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zip_saves_drafts_and_round_trips_a_model_and_binary_assets() {
        let temp = tempfile::tempdir().unwrap();
        let main = Input::New("Bracket".into()).create(temp.path()).unwrap().main;
        let root = main.parent().unwrap();
        fs::create_dir(root.join("parts")).unwrap();
        fs::write(root.join("parts/dim.scad"), "width=3;").unwrap();
        fs::write(root.join("parts/face.png"), [255, 0, 1, 9]).unwrap();
        fs::write(root.join("ignored.exe"), "ignored").unwrap();
        let mut ws = Workspace::open(root, Some(&main)).unwrap();
        ws.current_mut().editor.source = "include <parts/dim.scad>\ncube([width,5,2]);".into();
        ws.activate("parts/dim.scad").unwrap();
        ws.current_mut().editor.source = "width=17;".into();
        let zip = temp.path().join("Bracket.zip");
        ws.prepare_zip().unwrap().save(&zip).unwrap();
        assert!(!ws.dirty());
        assert_eq!(fs::read_to_string(root.join("parts/dim.scad")).unwrap(), "width=17;");
        let new_main = Input::Import(zip).create(temp.path()).unwrap().main;
        assert_eq!(new_main, temp.path().join("Bracket 2/main.scad"));
        let copy_root = new_main.parent().unwrap();
        assert_eq!(fs::read(copy_root.join("parts/face.png")).unwrap(), [255, 0, 1, 9]);
        assert!(!copy_root.join("ignored.exe").exists());
        let mut restored = Workspace::open(copy_root, Some(&new_main)).unwrap();
        let model = build(&mut Service::default(), restored.job(Default::default()), &|| false).unwrap();
        let Geometry::Solid(mesh) = model.geometry.as_ref() else { panic!() };
        assert_eq!(mesh.bounds().unwrap().size(), [17., 5., 2.]);
    }
    #[test]
    fn zip_rejects_source_conflicts_and_keeps_the_previous_archive() {
        let dir = tempfile::tempdir().unwrap();
        let main = Input::New(String::new()).create(dir.path()).unwrap().main;
        let zip = dir.path().join("keep.zip");
        fs::write(&zip, "previous").unwrap();
        let mut ws = Workspace::open(main.parent().unwrap(), Some(&main)).unwrap();
        let export = ws.prepare_zip().unwrap();
        fs::write(&main, "other edit").unwrap();
        assert!(export.save(&zip).is_err());
        ws.current_mut().editor.source = "local edit".into();
        assert!(ws.prepare_zip().is_err());
        assert_eq!(fs::read_to_string(main).unwrap(), "other edit");
        assert_eq!(fs::read_to_string(zip).unwrap(), "previous");
        assert!(ws.dirty());
    }
    #[test]
    fn scratch_zip_and_standalone_import_leave_the_original_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::scratch(String::new());
        ws.current_mut().editor.source = "cube(8);".into();
        let zip = dir.path().join("box.zip");
        ws.prepare_zip().unwrap().save(&zip).unwrap();
        assert!(ws.dirty());
        let path = Input::Import(zip).create(dir.path()).unwrap().main;
        let other = Input::Import(path.clone()).create(dir.path()).unwrap().main;
        assert_ne!(path, other);
        assert_eq!(fs::read_to_string(path).unwrap(), "cube(8);");
        assert_eq!(fs::read_to_string(other).unwrap(), "cube(8);");
    }
    fn archive(dir: &Path, names: &[&str]) -> Input {
        let path = dir.join("import.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for name in names {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"cube(1);").unwrap();
        }
        zip.finish().unwrap();
        Input::Import(path)
    }
    #[test]
    fn strips_one_wrapper_and_ignores_macos_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let main = archive(dir.path(), &["__MACOSX/a.scad", "Gear/parts/hub.scad", "Gear/main.scad"])
            .create(dir.path())
            .unwrap()
            .main;
        assert_eq!(main, dir.path().join("Gear/main.scad"));
        assert!(dir.path().join("Gear/parts/hub.scad").is_file());
    }
    #[test]
    fn nested_entry_keeps_sibling_assets_in_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let created = archive(dir.path(), &["kit/src/main.scad", "kit/assets/model.stl"]).create(dir.path()).unwrap();
        let ws = created.open().unwrap();
        assert_eq!(ws.target().path.as_ref(), Some(&created.main));
        assert!(ws.files.contains(&"assets/model.stl".to_string()));
        assert_eq!(ws.folder().unwrap().root(), dir.path().join("kit"));
    }
    #[test]
    fn invalid_archives_publish_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects");
        for names in [
            vec!["a.scad", "../escape.scad"],
            vec!["a.scad", "A.SCAD"],
            vec!["readme.txt"],
            vec!["dir/CON.scad"],
            vec!["file:stream.scad"],
            vec!["dir\\escape.scad"],
        ] {
            assert!(archive(dir.path(), &names).create(&root).is_err(), "{names:?}");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
        assert!(Input::New("../escape".into()).create(&root).is_err());
        let mut left = 3;
        assert!(copy(&b"1234"[..], &mut vec![], &mut left).is_err());
    }
}
