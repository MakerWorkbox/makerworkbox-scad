//! Portable SCAD models. Keep immutable source bytes shared across the undo stack.
use super::{History, Project};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use customizer_runtime::{Document, Overrides};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Model {
    pub id: String,
    pub entry: String,
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    files: Arc<BTreeMap<String, String>>,
    settings: String,
    #[serde(skip)]
    content: Arc<Assets>,
}

pub(super) type Assets = BTreeMap<String, Arc<String>>;

pub(super) fn assets(models: &[Model]) -> Assets {
    models
        .iter()
        .flat_map(|model| {
            model
                .content
                .iter()
                .map(|(key, bytes)| (key.clone(), bytes.clone()))
        })
        .collect()
}

pub(super) fn connect(models: &mut [Model], assets: &Assets) {
    for model in models {
        let files = model
            .files
            .values()
            .filter_map(|key| assets.get(key).map(|bytes| (key.clone(), bytes.clone())))
            .collect();
        model.content = Arc::new(files);
    }
}
impl Model {
    pub fn new(doc: &Document, values: &Overrides, origin: Option<String>) -> Result<Self, String> {
        let content = doc
            .snapshot()
            .into_iter()
            .map(|(k, v)| (doc.lock().files[&k].clone(), Arc::new(STANDARD.encode(v))))
            .collect();
        Ok(Self {
            id: uuid::Uuid::new_v4().to_string(),
            entry: doc.entry().into(),
            origin,
            based_on: None,
            files: Arc::new(doc.lock().files.clone()),
            content: Arc::new(content),
            settings: doc.save(values)?,
        })
    }
    pub fn with_values(&self, doc: &Document, values: &Overrides) -> Result<Self, String> {
        Ok(Self {
            settings: doc.save(values)?,
            ..self.clone()
        })
    }
    pub fn matches(&self, doc: &Document) -> bool {
        self.entry == doc.entry() && *self.files == doc.lock().files
    }

    pub fn revision(&self) -> String {
        // The deterministic saved settings include every file digest, the engine, schema and overrides.
        customizer_runtime::digest(self.settings.as_bytes())
    }

    pub fn open(&self) -> Result<(Document, Overrides), String> {
        self.read(false)
    }

    pub fn upgrade(&self) -> Result<Self, String> {
        let (doc, values) = self.read(true)?;
        self.with_values(&doc, &values)
    }

    fn read(&self, upgrade: bool) -> Result<(Document, Overrides), String> {
        let files = self
            .files
            .iter()
            .map(|(name, hash)| {
                let data = self
                    .content
                    .get(hash)
                    .ok_or_else(|| format!("Missing model asset: {name}"))?;
                STANDARD
                    .decode(data.as_str())
                    .map(|v| (name.clone(), v))
                    .map_err(|_| format!("Invalid model asset: {name}"))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let (doc, values) = if upgrade {
            Document::upgrade_engine(files, &self.settings)?
        } else {
            Document::reopen_files(files, &self.settings)?
        };
        if doc.entry() != self.entry || *self.files != doc.lock().files {
            return Err("The model entry or dependency list changed.".into());
        }
        Ok((doc, values))
    }
}

pub(super) fn validate(models: &[Model]) -> Result<(), String> {
    let mut ids = HashSet::new();
    if models.len() > 100 {
        return Err("A project can contain up to 100 SCAD models.".into());
    }
    for model in models {
        let id = uuid::Uuid::parse_str(&model.id).map_err(|_| "Invalid SCAD model ID.")?;
        if id.is_nil() || !ids.insert(id) {
            return Err("Each model needs a unique ID.".into());
        }
        if let Some(origin) = &model.origin
            && !super::origin::parts(origin).is_ok_and(|(_, path)| path == model.entry)
        {
            return Err("The model's source link does not match its entry.".into());
        }
        if let Some(url) = &model.based_on
            && super::origin::parts(url).is_err()
        {
            return Err("Invalid SCAD attribution link.".into());
        }
        if model.files.len() > 500 {
            return Err("A model exceeds 500 files.".into());
        }
    }
    Ok(())
}

impl History {
    pub(crate) fn replace_model(
        &mut self,
        before: &Model,
        mut next: Model,
    ) -> Result<Model, String> {
        let mut project = self.current.clone();
        let target = project
            .models
            .iter_mut()
            .find(|m| *m == before)
            .ok_or("This part changed. Open it again before replacing it.")?;
        next.id.clone_from(&before.id);
        if *target == next {
            return Ok(target.clone());
        }
        *target = next.clone();
        super::encode(&project)?;
        self.commit(project);
        Ok(next)
    }

    pub(crate) fn remove_model(&mut self, id: &str) {
        let mut next = self.current.clone();
        next.models.retain(|m| m.id != id);
        self.commit(next);
    }
    pub(crate) fn put_model(&mut self, model: Model) -> Result<(), String> {
        let mut models = self.current.models.clone();
        let mut added = false;
        if let Some(existing) = models.iter_mut().find(|m| m.id == model.id) {
            if !Arc::ptr_eq(&existing.files, &model.files) {
                return Err("Reopen this model before editing.".into());
            }
            *existing = model;
        } else {
            if models.len() >= 100 {
                return Err("A project can contain up to 100 SCAD models.".into());
            }
            added = true;
            models.push(model);
        }
        let next = Project {
            models,
            ..self.current.clone()
        };
        // Check the actual deduplicated project before changing history on import.
        if added {
            super::encode(&next)?;
        }
        self.commit(next);
        Ok(())
    }
}

#[test]
fn project_models_are_portable_undoable_and_checked() {
    let doc = Document::from_files(
        "part.scad",
        BTreeMap::from([
            (
                "part.scad".into(),
                b"width=4;\ninclude <lib/box.scad>\nbox(width);".to_vec(),
            ),
            ("lib/box.scad".into(), b"module box(w){cube(w);}".to_vec()),
        ]),
    )
    .unwrap();
    let first = Model::new(&doc, &Overrides::new(), None).unwrap();
    let mut h = History::default();
    h.put_model(first.clone()).unwrap();

    let overrides = Overrides::from([("width".into(), customizer_runtime::Literal::Number(8.))]);
    let edited = first.with_values(&doc, &overrides).unwrap();
    h.put_model(edited.clone()).unwrap();
    h.undo();
    assert_eq!(h.project().models, [first]);
    h.redo();
    h.put_model(Model::new(&doc, &Overrides::new(), None).unwrap())
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two-parts.mwb");
    super::save(&path, h.project()).unwrap();
    let mut reopened = super::open(&path).unwrap();
    assert_eq!(reopened, *h.project());
    let (portable, values) = reopened.models[0].open().unwrap();
    assert_eq!(values, overrides);
    portable.render(&values, false, &|| false).unwrap();
    assert!(validate(&[edited.clone(), edited]).is_err());
    Arc::make_mut(&mut reopened.models[0].files).insert(
        "lib/box.scad".into(),
        STANDARD.encode("module box(w){cube(1);}"),
    );
    assert!(reopened.models[0].open().is_err());
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(data["model_files"].as_object().unwrap().len(), 2);
    data["models"][0]["settings"] = "broken".into();
    std::fs::write(&path, data.to_string()).unwrap();
    let recovered = super::open(&path).unwrap();
    assert!(recovered.models[0].open().is_err());
    assert!(recovered.models[1].open().is_ok());
    assert_eq!(recovered.layout, h.project().layout);
}
