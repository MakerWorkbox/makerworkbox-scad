use super::*;
use crate::{
    labels::Label,
    project::{Project, SlotLabels},
};

struct Row {
    index: usize,
    slot: usize,
    enabled: bool,
    label: Label,
}

pub(super) struct Batch {
    interior: bool,
    original: Layout,
    rows: Vec<Row>,
    error: Option<String>,
}

impl Batch {
    pub(super) fn new(
        plan: &Layout,
        project: &Project,
        selected: Option<usize>,
        interior: bool,
    ) -> Self {
        let mut rows = Vec::new();
        for (i, tile) in plan.tiles.iter().enumerate() {
            if selected.is_some_and(|s| s != i) {
                continue;
            }
            let mut bin = tile.bin.clone();
            bin.finish.label = crate::bin::Label::Snap;
            let labels = match &tile.labels {
                Some(a) => a
                    .base
                    .as_ref()
                    .or_else(|| a.slots.as_ref()?.paused.as_ref())
                    .ok_or_else(|| String::from("Missing label"))
                    .and_then(|base| Label::placed(&bin, base, a.slots.as_ref())),
                None => Label::for_bin(&Project {
                    bin,
                    printer: project.printer.clone(),
                    label_defaults: project.label_defaults.clone(),
                    ..Default::default()
                })
                .map(|(mut l, n)| {
                    l.set_caption(&tile.name);
                    vec![l; n as usize]
                }),
            };
            // Keep the row available for removal even if a holder no longer fits.
            let fallback = tile
                .labels
                .as_ref()
                .and_then(|a| a.base.clone())
                .unwrap_or_default();
            for (slot, label) in labels
                .unwrap_or_else(|_| vec![fallback])
                .into_iter()
                .enumerate()
            {
                rows.push(Row {
                    index: i,
                    slot,
                    enabled: tile.labels.as_ref().map_or(
                        interior
                            && tile.bin.finish.label == crate::bin::Label::Snap
                            && !tile.name.trim().is_empty(),
                        |a| a.base.is_some(),
                    ),
                    label,
                });
            }
        }
        Self {
            interior,
            original: plan.clone(),
            rows,
            error: None,
        }
    }

    fn apply(&self, plan: &Layout) -> Result<Layout, String> {
        if plan != &self.original {
            return Err("The layout changed. Reopen Labels to use the new layout.".into());
        }
        let mut next = plan.clone();
        for group in self.rows.chunk_by(|a, b| a.index == b.index) {
            let i = group[0].index;
            let tile = &mut next.tiles[i];
            if !group.iter().any(|r| r.enabled) {
                if self.interior
                    && tile.bin.finish.label == crate::bin::Label::Snap
                    && !tile.name.trim().is_empty()
                    && tile.labels.as_ref().is_none_or(|a| a.base.is_some())
                {
                    tile.attach(None, None);
                } else if tile.labels.as_ref().is_some_and(|a| a.base.is_some()) {
                    tile.labels = None;
                }
                continue;
            }
            if group.iter().any(|r| !r.label.marked()) {
                return Err(format!(
                    "Bin {} needs text or a symbol in every slot.",
                    i + 1
                ));
            }
            tile.bin.finish.label = crate::bin::Label::Snap;
            if let Some(existing) = &tile.labels
                && let Some(base) = &existing.base
                && tile.bin.finish.label == plan.tiles[i].bin.finish.label
                && Label::placed(&tile.bin, base, existing.slots.as_ref())
                    .is_ok_and(|current| current.iter().eq(group.iter().map(|r| &r.label)))
            {
                continue;
            }
            let labels: Vec<_> = group.iter().map(|r| r.label.clone()).collect();
            let previous = tile.labels.as_deref();
            let mut slots = previous.and_then(|a| a.slots.clone());
            let same = labels.iter().all(|l| l == &labels[0]);
            let individual = slots.as_ref().is_some_and(|s| s.individual);
            if let Some(old) = &mut slots {
                old.paused = None;
            }
            let base = if individual || !same {
                if slots.as_ref().is_some_and(|s| !s.individual) {
                    return Err(format!(
                        "Bin {} has saved individual designs. Enable them in Builder before editing separate slots.",
                        i + 1
                    ));
                }
                let slots = slots.get_or_insert_with(|| SlotLabels {
                    individual: true,
                    paused: None,
                    designs: Vec::new(),
                });
                // Keep hidden slots when a divider temporarily reduces the holder count.
                slots.designs.splice(
                    0..labels.len().min(slots.designs.len()),
                    labels.iter().cloned(),
                );
                previous
                    .and_then(|a| a.base.clone().or_else(|| a.slots.as_ref()?.paused.clone()))
                    .unwrap_or_else(|| labels[0].clone())
            } else {
                labels[0].clone()
            };
            let fitted = Label::placed(&tile.bin, &base, slots.as_ref())
                .map_err(|e| format!("Bin {} · {e}", i + 1))?;
            if fitted.len() != labels.len() {
                return Err(format!("Check the holder count on bin {}.", i + 1));
            }
            tile.attach(base, slots);
        }
        next.validate()?;

        Ok(next)
    }

    pub(super) fn show(&mut self, ctx: &egui::Context, plan: &mut Layout) -> bool {
        let modal=egui::Modal::new(egui::Id::unique("drawer-labels")).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()-64.).clamp(270.,520.));
            ui.heading("Bin labels");
            ui.label("Type a label to add a snap holder. Clear the checkbox to remove the label and keep the holder.");
            egui::ScrollArea::vertical().max_height((ctx.content_rect().height()-240.).max(85.)).show(ui,|ui|{
                for group in self.rows.chunk_by_mut(|a,b|a.index==b.index){
                    let i=group[0].index;
                    let t=&self.original.tiles[i];
                    let mut enabled=group[0].enabled;
                    for row in group.iter_mut(){
                        ui.push_id((i,row.slot),|ui|ui.horizontal(|ui|{
                            if row.slot==0{
                                ui.checkbox(&mut enabled,format!("Bin {}",i+1)).on_hover_text(t.bin.size_label());
                            }else{ui.label(format!("Slot {}",row.slot+1));}
                            ui.add_sized([80.,26.],egui::Label::new(&t.name).truncate()).on_hover_text(&t.name);
                            let field=ui.add(egui::TextEdit::singleline(row.label.caption_mut()).hint_text("Label text").char_limit(200).desired_width(ui.available_width()));
                            field.widget_info(||egui::WidgetInfo::labeled(egui::Role::TextInput,true,format!("Bin {} slot {}",i+1,row.slot+1)));
                            if field.changed(){enabled=true;}
                        }));
                    }
                    for row in group{row.enabled=enabled;}
                }
            });
            if let Some(e)=&self.error{ui.colored_label(ui.visuals().error_fg_color,e);}
            ui.horizontal(|ui|{
                if ui.button("Cancel").clicked(){ui.close();}
                if ui.add(primary("Apply labels")).clicked(){
                    match self.apply(plan){Ok(next)=>{*plan=next;ui.close();},Err(e)=>self.error=Some(e)}
                }
            });
        });
        modal.should_close()
    }
}

#[test]
fn batch_preserves_bin_identity_and_requires_current_layout() {
    let mut project = Project::default();
    for x in [0, 2, 4] {
        project
            .layout
            .tiles
            .push(Tile::new(x, 0, Bin::web_preset()));
    }
    let mut draft = Batch::new(&project.layout, &project, None, false);
    for (r, text) in draft.rows.iter_mut().zip(["M3", "M4", "M5"]) {
        r.enabled = true;
        r.label.set_caption(text);
    }
    let next = draft.apply(&project.layout).unwrap();
    assert!(draft.apply(&next).is_err());
    let jobs = next.jobs(&[]).unwrap();
    assert_eq!(jobs.iter().map(crate::queue::Job::copies).sum::<u16>(), 6);
    let one = Batch::new(&next, &project, Some(1), false);
    assert_eq!(one.apply(&next).unwrap(), next);
}

#[test]
fn editing_caption_keeps_hidden_slots_and_shared_artwork() {
    let mut bin = Bin::web_preset();
    bin.columns = 2;
    bin.finish.per_slot = true;
    let mut t = Tile::new(0, 0, bin);
    let original = Label::sample();
    let mut hidden = original.clone();
    hidden.set_caption("Hidden");
    t.attach(
        original.clone(),
        Some(SlotLabels {
            individual: true,
            paused: None,
            designs: vec![original.clone(), original.clone(), hidden.clone()],
        }),
    );
    let mut project = Project::default();
    project.layout.add(t).unwrap();
    let mut draft = Batch::new(&project.layout, &project, None, false);
    draft.rows[1].label.set_caption("M8");
    let next = draft.apply(&project.layout).unwrap();
    let attachment = next.tiles[0].labels.as_ref().unwrap();
    assert_eq!(attachment.base, Some(original));
    assert_eq!(attachment.slots.as_ref().unwrap().designs[2], hidden);
    let mut history = crate::History::default();
    history.copy_placement(&next.tiles[0]).unwrap();
    let mut copy = Tile::new(0, 0, history.bin());
    copy.copy_artwork(history.project());
    assert_eq!(copy.labels.unwrap().slots, attachment.slots);
}

#[test]
fn queue_limits_do_not_prevent_saving_a_drawer() {
    let mut project = Project::default();
    project.layout.width = 42. * 17.;
    project.layout.depth = 42. * 17.;
    for x in 0..17 {
        for y in 0..17 {
            let mut bin = Bin::web_preset();
            bin.width = 1;
            project.layout.tiles.push(Tile::new(x, y, bin));
        }
    }
    let mut draft = Batch::new(&project.layout, &project, None, false);
    for row in &mut draft.rows {
        row.enabled = true;
        row.label.set_caption("M3");
    }
    let next = draft.apply(&project.layout).unwrap();
    assert!(next.jobs(&[]).is_err());
}

#[test]
fn copying_a_bin_without_a_holder_does_not_activate_stored_artwork() {
    let p = Project {
        bin_label: Some(Label::sample()),
        ..Default::default()
    };
    let mut t = Tile::new(0, 0, p.bin.clone());
    t.copy_artwork(&p);
    assert!(t.labels.is_none());
    let mut plan = Layout::default();
    plan.add(t).unwrap();
    assert_eq!(plan.jobs(&[]).unwrap().len(), 1);
}

#[test]
fn clearing_case_label_suppresses_automatic_name_on_reopen() {
    let d = crate::cases::Design::default();
    let mut history = crate::History::default();
    history.set_interior(d.fixture_plan()).unwrap();
    let plan = history.project().interior.as_ref().unwrap();
    let mut batch = Batch::new(plan, history.project(), None, true);
    for row in &mut batch.rows {
        row.enabled = false;
    }
    history.set_interior(batch.apply(plan).unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kit.mwb");
    crate::project::save(&path, history.project()).unwrap();
    history.load(crate::project::open(&path).unwrap());
    history.queue_kit(true).unwrap();
    assert!(
        !history
            .project()
            .jobs
            .iter()
            .any(|j| matches!(j, crate::queue::Job::Label { .. }))
    );
}

#[test]
fn hf_project_reopens_with_resized_bin_label_and_printable_3mf() {
    use crate::{project, queue};
    let mut p = Project {
        layout: Layout::for_case(Case::Medium),
        ..Default::default()
    };
    let mut bin = Case::Medium.bin();
    bin.width = 2;
    p.layout.add(Tile::new(0, 0, bin)).unwrap();
    let mut labels = Batch::new(&p.layout, &p, None, false);
    labels.rows[0].enabled = true;
    labels.rows[0].label.set_caption("M3");
    p.layout = labels.apply(&p.layout).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("organizer.mwb");
    project::save(&path, &p).unwrap();
    let mut reopened = project::open(&path).unwrap();
    assert_eq!(reopened, p);
    reopened.jobs = reopened.layout.jobs(&[]).unwrap();
    assert_eq!(reopened.jobs.iter().map(queue::Job::copies).sum::<u16>(), 2);
    let batch = queue::Batch::build(
        &mut scad_engine::Engine::default(),
        reopened.jobs.clone(),
        queue::Bed::new(None),
        &|| false,
    )
    .unwrap();
    let export = dir.path().join("parts.3mf");
    batch.export(&reopened, &export, None).unwrap();
    let mut archive = zip::ZipArchive::new(std::fs::File::open(export).unwrap()).unwrap();
    assert!(archive.by_name("3D/3dmodel.model").unwrap().size() > 0);
}
