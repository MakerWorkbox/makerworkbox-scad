use super::{Job, Layout, Tile};
use crate::{
    bin,
    labels::Label,
    project::{self, SlotLabels},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Attachment {
    id: String,
    pub base: Option<Label>,
    pub slots: Option<SlotLabels>,
}

impl Tile {
    pub(crate) fn duplicate(&self) -> Self {
        let mut tile = self.clone();
        if let Some(a) = &mut tile.labels {
            a.id = uuid::Uuid::new_v4().to_string();
        }
        tile
    }

    pub(crate) fn copy_artwork(&mut self, project: &project::Project) {
        if self.bin.finish.label != bin::Label::Snap
            || (project.bin_label.is_none() && project.slot_labels.is_none())
        {
            self.labels = None;
            return;
        }
        self.attach(project.bin_label.clone(), project.slot_labels.clone());
    }
    pub(crate) fn attach(&mut self, base: impl Into<Option<Label>>, slots: Option<SlotLabels>) {
        let base = base.into();
        // An explicit empty attachment opts out of automatic case name labels.
        let id = self
            .labels
            .as_ref()
            .map_or_else(|| uuid::Uuid::new_v4().to_string(), |a| a.id.clone());
        self.labels = Some(Box::new(Attachment { id, base, slots }));
    }

    pub(super) fn label_jobs(&self, jobs: &mut Vec<Job>) -> Result<(), String> {
        let Some(attachment) = &self.labels else {
            return Ok(());
        };
        let Some(base) = attachment.base.as_ref() else {
            return Ok(());
        };
        if self.bin.finish.label != bin::Label::Snap {
            return Err("Enable a snap holder or remove the labels.".into());
        }
        for label in Label::placed(&self.bin, base, attachment.slots.as_ref())? {
            if !label.marked() {
                return Err("Add text or a symbol to each attached label.".into());
            }
            Job::add(
                jobs,
                Job::Label {
                    label: Box::new(label),
                    copies: 1,
                },
            );
        }
        Ok(())
    }
}

impl Layout {
    pub(crate) fn has_labels(&self) -> bool {
        self.tiles.iter().any(|t| t.labels.is_some())
    }
    pub(super) fn validate_labels(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        for attachment in self.tiles.iter().filter_map(|t| t.labels.as_ref()) {
            let id = uuid::Uuid::parse_str(&attachment.id).map_err(|_| "Invalid placement ID.")?;
            if id.is_nil() || !ids.insert(id) {
                return Err("Each labelled bin needs a unique placement ID.".into());
            }
            if let Some(base) = &attachment.base {
                project::check_bin_label(base)?;
            }
            project::check_slots(attachment.slots.as_ref(), attachment.base.as_ref())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bin::Bin, project::History};
    #[test]
    fn attached_labels_move_duplicate_queue_and_round_trip() {
        let mut h = History::default();
        let mut plan = Layout {
            width: 336.,
            depth: 84.,
            ..Default::default()
        };
        let mut tile = Tile::new(0, 0, Bin::web_preset());
        tile.attach(Label::sample(), None);
        plan.add(tile.clone()).unwrap();
        plan.add(tile.duplicate()).unwrap();
        plan.add(tile.duplicate()).unwrap();
        plan.tiles.swap(0, 2);
        plan.validate().unwrap();
        let jobs = plan.jobs(&[]).unwrap();
        assert_eq!(
            jobs.iter()
                .filter(|j| matches!(j, Job::Label { .. }))
                .map(Job::copies)
                .sum::<u16>(),
            3
        );
        h.set_layout(plan.clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("labels.mwb");
        project::save(&path, h.project()).unwrap();
        assert_eq!(project::open(&path).unwrap(), *h.project());
        let bytes = project::encode(h.project()).unwrap();
        let mut saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(saved["version"], 24);
        saved["version"] = 23.into();
        std::fs::write(&path, saved.to_string()).unwrap();
        assert!(project::open(&path).is_err());
        h.undo();
        assert!(!h.project().layout.has_labels());
        plan.tiles[0].labels = plan.tiles[1].labels.clone();
        assert!(plan.validate().is_err());
    }
    #[test]
    fn slot_settings_survive_and_failed_queues_are_atomic() {
        let mut bin = Bin::web_preset();
        bin.columns = 2;
        bin.finish.per_slot = true;
        let mut tile = Tile::new(0, 0, bin);
        let mut second = Label::sample();
        second.id = "second".into();
        tile.attach(
            Label::sample(),
            Some(SlotLabels {
                individual: true,
                paused: None,
                designs: vec![Label::sample(), second],
            }),
        );
        let mut plan = Layout::default();
        plan.add(tile).unwrap();
        let jobs = plan.jobs(&[]).unwrap();
        assert_eq!(jobs.iter().map(Job::copies).sum::<u16>(), 3);
        plan.tiles[0].bin.finish.label = bin::Label::None;
        assert!(plan.jobs(&jobs).is_err());
        assert_eq!(jobs.iter().map(Job::copies).sum::<u16>(), 3);
    }
}
