use super::*;
use serde_json::{Value, json};
use std::io::Read;

type Overrides = BTreeMap<String, Literal>;

fn decode(default: &Literal, stored: &Value) -> Option<Literal> {
    if matches!(default, Literal::String(_)) {
        return Some(Literal::String(match stored {
            Value::String(s) => s.clone(),
            Value::Number(_) | Value::Bool(_) => stored.to_string(),
            _ => return None,
        }));
    }
    let parsed;
    let value = if let Some(s) = stored.as_str() {
        parsed = serde_json::from_str::<Value>(s).ok()?;
        &parsed
    } else {
        stored
    };
    Some(match default {
        Literal::Bool(_) => Literal::Bool(value.as_bool()?),
        Literal::Number(_) => Literal::Number(value.as_f64()?),
        Literal::Vector(_) => Literal::Vector(value.as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?),
        Literal::String(_) => unreachable!(),
    })
}
fn load(params: &[Parameter], set: &Value) -> Overrides {
    params
        .iter()
        .filter_map(|p| {
            let v = decode(&p.default, set.get(&p.name)?)?;
            (v != p.default).then(|| (p.name.clone(), v))
        })
        .collect()
}
fn snapshot(params: &[Parameter], values: &Overrides) -> Value {
    let mut set = json!({});
    for p in params {
        let value = values.get(&p.name).unwrap_or(&p.default);
        set[&p.name] = Value::String(match value {
            Literal::String(s) => s.clone(),
            Literal::Vector(v) => format!("[{}]", v.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")),
            other => source(other),
        });
    }
    set
}

struct File {
    path: PathBuf,
    original: Option<Vec<u8>>,
    data: Value,
}
impl File {
    fn read(path: PathBuf) -> Result<Self, String> {
        let original = match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
            Ok(meta) if !meta.is_file() => return Err("Choose a regular JSON file for presets.".into()),
            Ok(_) => {
                const MAX: u64 = 8 * 1024 * 1024;
                let mut bytes = vec![];
                fs::File::open(&path)
                    .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
                    .map_err(|e| e.to_string())?;
                if bytes.len() as u64 > MAX {
                    return Err("The preset file exceeds 8 MB.".into());
                }
                Some(bytes)
            }
        };
        let data = match &original {
            Some(bytes) => serde_json::from_slice(bytes).map_err(|e| format!("Invalid preset file. {e}"))?,
            None => json!({"parameterSets":{},"fileFormatVersion":"1"}),
        };
        if data.get("fileFormatVersion").is_some_and(|v| v != "1" && v != 1)
            || !data["parameterSets"].as_object().is_some_and(|sets| sets.values().all(Value::is_object))
        {
            return Err(format!("{} is not a supported preset file.", path.display()));
        }
        Ok(Self { path, original, data })
    }
    fn store(mut self, name: &str, value: Option<Value>) -> Result<(), String> {
        let sets = self.data["parameterSets"].as_object_mut().ok_or("Invalid presets.")?;
        if let Some(set) = value {
            let Value::Object(set) = set else { return Err("Invalid preset.".into()) };
            let old = sets.entry(name).or_insert_with(|| json!({})).as_object_mut().ok_or("Invalid preset.")?;
            old.extend(set);
        } else {
            sets.shift_remove(name).ok_or("Preset not found.")?;
        }
        self.data["fileFormatVersion"] = json!("1");
        let mut bytes = serde_json::to_vec_pretty(&self.data).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("The preset file exceeds 8 MB.".into());
        }
        if let Some(old) = self.original {
            return write(&self.path, &bytes, Some(&old));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(self.path.parent().ok_or("Missing project path.")?)
            .map_err(|e| e.to_string())?;
        tmp.write_all(&bytes).and_then(|_| tmp.as_file().sync_all()).map_err(|e| e.to_string())?;
        tmp.persist_noclobber(&self.path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Menu {
    file: Option<Result<File, String>>,
    prompt: Option<(bool, String)>,
    error: Option<String>,
}
impl Menu {
    pub fn show(&mut self, ui: &mut Ui, path: Option<&Path>, params: &[Parameter], values: &mut Overrides) -> bool {
        let path = path
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("scad")))
            .map(|p| p.with_extension("json"));
        let mut changed = false;
        let Some(path) = path else {
            ui.menu_button("Presets", |ui| {
                ui.label("Save the SCAD file before using presets.");
            });
            return false;
        };
        if self.file.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|f| f.path != path)) {
            *self = Self::default();
        }
        let popup = ui.menu_button("Presets", |ui| {
            let file = match self.file.get_or_insert_with(|| File::read(path.clone())) {
                Ok(file) => file,
                Err(e) => {
                    ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    return;
                }
            };
            let sets = file.data["parameterSets"].as_object().unwrap();
            egui::ScrollArea::vertical().max_height(230.).show(ui, |ui| {
                for (name, set) in sets {
                    if ui.button(name).clicked() {
                        *values = load(params, set);
                        changed = true;
                        ui.close();
                    }
                }
            });
            if ui.button("Save as preset…").clicked() {
                self.prompt = Some((false, String::new()));
                ui.close();
            }
            if let Some(first) = sets.keys().next()
                && ui.button("Delete a preset…").clicked()
            {
                self.prompt = Some((true, first.clone()));
                ui.close();
            }
        });
        if popup.inner.is_none() && self.prompt.is_none() {
            self.file = None;
        }
        if let Some((delete, name)) = &mut self.prompt
            && let Some(Ok(file)) = &self.file
        {
            let mut submit = false;
            let mut cancel = false;
            let sets = file.data["parameterSets"].as_object().unwrap();
            let modal = egui::Modal::new(egui::Id::unique("scad-preset")).show(ui.ctx(), |ui| {
                ui.set_width(300.);
                if *delete {
                    ui.heading("Delete a preset");
                    egui::ComboBox::from_id_salt("preset-delete").selected_text(name.as_str()).show_ui(ui, |ui| {
                        for item in sets.keys() {
                            ui.selectable_value(name, item.clone(), item);
                        }
                    });
                } else {
                    ui.heading("Name of the preset");
                    ui.text_edit_singleline(name);
                }
                let exists = sets.contains_key(name.trim());
                if exists && !*delete {
                    ui.label("This will replace the saved preset.");
                }
                ui.horizontal(|ui| {
                    cancel = ui.button("Cancel").clicked();
                    submit = ui
                        .add_enabled(
                            !name.trim().is_empty(),
                            egui::Button::new(if *delete {
                                "Delete"
                            } else if exists {
                                "Replace"
                            } else {
                                "Save"
                            }),
                        )
                        .clicked();
                });
            });
            if submit {
                let set = (!*delete).then(|| snapshot(params, values));
                let key = if *delete { name.as_str() } else { name.trim() };
                if let Some(Ok(file)) = self.file.take() {
                    self.error = file.store(key, set).err();
                }
            }
            if cancel || submit || modal.should_close() {
                self.prompt = None;
                self.file = None;
            }
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_standalone_presets_and_round_trip_values() {
        let mut c = Customizer::default();
        c.refresh(include_str!("../../../../../app/examples/files/sign.scad"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sign.json");
        fs::write(&path, include_bytes!("../../../../../app/examples/files/sign.json")).unwrap();
        let file = File::read(path.clone()).unwrap();
        let loaded = load(&c.params, &file.data["parameterSets"]["Congo Sign"]);
        let set = snapshot(&c.params, &loaded);
        assert_eq!(set["Message"], "Congratulations");
        assert_eq!(set["radius"], "67");
        file.store("µ", Some(json!({"other_version":"keep"}))).unwrap();
        File::read(path.clone()).unwrap().store("µ", Some(set)).unwrap();
        let again = File::read(path.clone()).unwrap();
        assert_eq!(again.data["parameterSets"]["µ"]["other_version"], "keep");
        assert_eq!(load(&c.params, &again.data["parameterSets"]["µ"]), loaded);
        again.store("µ", None).unwrap();
        let after = File::read(path).unwrap();
        assert!(after.data["parameterSets"].get("µ").is_none());
        assert!(after.data["parameterSets"]["Welcome sign"].is_object());
    }
    #[test]
    fn reject_malformed_and_concurrent_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.json");
        let missing = File::read(path.clone()).unwrap();
        fs::write(&path, "{}").unwrap();
        assert!(missing.store("new", Some(json!({}))).is_err());
        assert!(File::read(path.clone()).is_err());
        fs::write(&path, r#"{"parameterSets":{}}"#).unwrap();
        let existing = File::read(path.clone()).unwrap();
        fs::write(&path, "other data").unwrap();
        assert!(existing.store("new", Some(json!({}))).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "other data");
        assert_eq!(decode(&Literal::Bool(false), &json!("true")), Some(Literal::Bool(true)));
        assert_eq!(decode(&Literal::Vector(vec![]), &json!("[1,2.5]")), Some(Literal::Vector(vec![1., 2.5])));
        assert!(decode(&Literal::Number(1.), &json!("cube(3);")).is_none());
    }
}
