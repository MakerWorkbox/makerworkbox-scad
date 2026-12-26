use super::*;
use scad_engine::{Part, Selection};
use workbox_cad_ui::{PartEvent, PartGizmo};

#[derive(Default)]
pub(super) struct Parts {
    pub gizmo: PartGizmo,
    pub selection: Option<Selection>,
    pub depth: usize,
    pub values: Vec<(String, f64)>,
    selecting: Option<(mpsc::Receiver<Selection>, Arc<()>)>,
    commit: bool,
    pub choose_after: Option<usize>,
}
fn editable(p: &Part) -> bool {
    !p.moves.is_empty() || p.transform.is_some()
}
fn preferred(s: &Selection) -> Option<usize> {
    let last = s.parts.iter().rev().find(|p| editable(p))?;
    if last.computed.iter().any(|(_, c)| c == "resize()")
        && let Some(r) = s.parts.iter().rev().find(|p| p.transform == Some("resize"))
    {
        return Some(r.depth);
    }
    Some(last.depth)
}
impl Parts {
    fn part(&self) -> Option<&Part> {
        self.selection.as_ref()?.parts.iter().find(|p| p.depth == self.depth)
    }
    pub fn cancel(&mut self) {
        self.gizmo.clear();
        self.gizmo.part = self.part().cloned();
        self.values.clear();
        self.commit = false;
        self.selecting = None;
        self.choose_after = None;
    }
    fn choose(&mut self, depth: usize) {
        self.depth = depth;
        self.gizmo.moving = false;
        self.cancel();
    }
    fn poll(&mut self) -> Result<(), String> {
        let Some((rx, _)) = &self.selecting else { return Ok(()) };
        let reply = rx.try_recv();
        if matches!(reply, Err(mpsc::TryRecvError::Empty)) {
            return Ok(());
        }
        self.selecting = None;
        let selection = reply.map_err(|_| "Select the part again.")?;
        let depth = preferred(&selection).ok_or_else(|| {
            selection
                .parts
                .last()
                .map(|p| format!("Open {} at line {} to change this part.", p.place.path, p.place.line))
                .unwrap_or_else(|| "This part was not found in the code.".into())
        })?;
        self.selection = Some(selection);
        self.choose(depth);
        Ok(())
    }
    fn update(&mut self, values: Vec<(String, f64)>, commit: bool) -> bool {
        let Some(part) = self.part() else { return false };
        let values: Vec<_> = values
            .into_iter()
            .filter(|(name, v)| part.moves.iter().chain(&part.sizes).any(|h| h.name == name && h.value != *v))
            .collect();
        self.commit = commit && !values.is_empty();
        if self.values == values {
            return false;
        }
        self.values = values;
        if self.values.is_empty() {
            self.gizmo.part = self.part().cloned();
            self.gizmo.clear_preview();
        }
        true
    }
}
impl Tool {
    pub(in crate::native) fn parts() -> Self {
        Self { parts: Some(Parts::default()), ..Default::default() }
    }
    pub(in crate::native) fn is_parts(&self) -> bool {
        self.parts.is_some()
    }
    pub(super) fn resume(selection: Selection, depth: usize, moving: bool) -> Self {
        let mut p = Parts { selection: Some(selection), ..Default::default() };
        p.choose(depth);
        p.gizmo.moving = moving;
        Self { parts: Some(p), ..Default::default() }
    }
    fn event(&mut self, event: PartEvent, ctx: &egui::Context, revision: u64, sender: &mpsc::Sender<Request>) {
        let Some(p) = self.parts.as_mut() else { return };
        match event {
            PartEvent::Pick(hit) => {
                let (send, rx) = mpsc::channel();
                let active = Arc::new(());
                *p = Parts { selecting: Some((rx, active.clone())), ..Default::default() };
                let _ = sender.send(Request::Select {
                    revision,
                    target: surface::Target::Hit(hit),
                    send,
                    active: Arc::downgrade(&active),
                });
            }
            PartEvent::Change(values, end) => {
                if !p.update(values, end) {
                    if end {
                        ctx.request_repaint();
                    }
                    return;
                }
            }
            PartEvent::Cancel => p.cancel(),
        }
        self.changed(ctx);
    }
    pub(super) fn part_bar(&mut self, ui: &mut Ui, ws: &mut Workspace) -> (bool, bool, Option<String>) {
        let p = self.parts.as_mut().unwrap();
        if p.selecting.is_some() && ui.input(|i| i.key_pressed(Key::Escape)) {
            p.cancel();
        }
        if let Err(e) = p.poll() {
            self.error = Some(e);
        }
        let mut close = false;
        let mut choose = None;
        let mut changed = false;
        let mut commit = false;
        let mut cancel = false;
        let mut hint = None;
        let mut show = false;
        ui.horizontal_wrapped(|ui| {
            if let Some(selection) = &p.selection {
                for part in &selection.parts {
                    let place = &part.place;
                    let b = egui::Button::new(&place.name).selected(part.depth == p.depth).frame_when_inactive(false);
                    if ui
                        .add_enabled(editable(part) && !p.commit, b)
                        .on_hover_text(format!("Line {} of {}", place.line, place.path))
                        .clicked()
                    {
                        choose = Some(part.depth);
                    }
                }
            }
            if let Some(part) = p.part() {
                if !part.moves.is_empty() && !part.sizes.is_empty() {
                    ui.separator();
                    ui.selectable_value(&mut p.gizmo.moving, false, "Resize");
                    ui.selectable_value(&mut p.gizmo.moving, true, "Move");
                }
                show = Icon::CodeXml.tool(ui, "Show the code").clicked();
            }
            close = Icon::X.tool(ui, "Close").clicked();
        });
        if let Some(part) = p.part().cloned() {
            if show {
                ws.active = ws.main();
                let doc = ws.current_mut();
                let start = part.place.from;
                let end = start + part.place.name.len();
                if doc.editor.source().get(start..end) == Some(part.place.name.as_str()) {
                    doc.editor.select_bytes(start..end);
                }
            }
            let mut edits = p.values.clone();
            let mut touched = false;
            ui.add_enabled_ui(!p.commit, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for h in part.moves.iter().chain(&part.sizes) {
                        let label = ui.label(h.name);
                        let mut v = edits.iter().find(|(n, _)| n == h.name).map_or(h.value, |(_, v)| *v);
                        let suffix = match part.transform {
                            Some("rotate") => "°",
                            Some("scale") => "×",
                            _ => "",
                        };
                        let r = ui
                            .add(egui::DragValue::new(&mut v).speed(0.1).max_decimals(6).suffix(suffix))
                            .labelled_by(label.id);
                        if r.changed() {
                            edits.retain(|(n, _)| n != h.name);
                            edits.push((h.name.into(), v));
                            touched = true;
                        }
                        if r.drag_stopped() || r.lost_focus() {
                            commit = true;
                        }
                    }
                })
            });
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
            }
            if cancel {
                p.cancel();
                changed = true;
            } else {
                if touched || commit || choose.is_some() {
                    changed |= p.update(edits, commit || choose.is_some());
                }
                if let Some(d) = choose {
                    if p.commit {
                        p.choose_after = Some(d);
                    } else {
                        p.choose(d);
                        changed = true;
                    }
                }
            }
            if p.values.is_empty() {
                if !part.computed.is_empty() {
                    hint = Some(format!(
                        "Computed from {}",
                        part.computed.iter().map(|(n, c)| format!("{n} = {c}")).collect::<Vec<_>>().join(", ")
                    ));
                } else {
                    hint = Some(
                        if part.transform.is_some() && part.sizes.is_empty() {
                            "Edit this transform in the code."
                        } else if part.transform == Some("rotate") {
                            "Drag inside the ring for 45° steps, on it for 5°, or outside for 1°. Hold Shift for 0.1°."
                        } else if !p.gizmo.moving && PartGizmo::has_corner_grips(&part) {
                            "Drag a face to resize or a teal corner to scale. Shift for fine steps."
                        } else if !part.sizes.is_empty() && !p.gizmo.moving {
                            "Drag a handle to resize. Hold Shift for finer steps."
                        } else {
                            "Drag an arrow to move. Hold Shift for finer steps."
                        }
                        .into(),
                    );
                }
            }
        } else {
            hint = Some(if p.selecting.is_some() { "Selecting…" } else { "Click a part to move or resize it." }.into());
        }
        let write = p.commit;
        if changed {
            self.changed(ui.ctx());
        }
        (close, write, hint)
    }
}
fn call_at(calls: &[scad_engine::Call], offset: usize) -> Option<Vec<usize>> {
    fn visit(
        calls: &[scad_engine::Call],
        offset: usize,
        path: &mut Vec<usize>,
        best: &mut Option<((bool, usize), Vec<usize>)>,
    ) {
        for call in calls {
            let len = path.len();
            path.extend_from_slice(&call.nodes);
            let p = &call.place;
            let key = (p.from != offset, p.to - p.from);
            if (p.from..=p.to).contains(&offset) && best.as_ref().is_none_or(|(k, _)| key < *k) {
                *best = Some((key, path.clone()));
            }
            visit(&call.children, offset, path, best);
            path.truncate(len);
        }
    }
    let mut best = None;
    visit(calls, offset, &mut vec![], &mut best);
    best.map(|(_, nodes)| nodes)
}
impl Workbench {
    pub(in crate::native) fn follow_cursor(&mut self, ctx: &egui::Context) {
        let Some((id, time)) = self.prefs.follow else {
            return;
        };
        if self.controls.running {
            return;
        }
        if Instant::now() < time {
            ctx.request_repaint_after(time.saturating_duration_since(Instant::now()));
            return;
        }
        self.prefs.follow = None;
        let editor = &self.workspace.current().editor;
        if editor.document != id
            || self.workspace.main() != self.workspace.active
            || self.controls.flat
            || self.controls.playing
            || self.inspector.is_some()
            || self.print.open
            || self.controls.inspecting()
            || self.modeling.as_ref().is_some_and(|t| !t.is_parts() || t.has_input())
        {
            return;
        }
        let Some(model) = &self.current else {
            return;
        };
        let Some(nodes) = call_at(&model.outline, editor.byte_offset()) else {
            return;
        };
        if let Some(p) = self.modeling.as_ref().and_then(|t| t.parts.as_ref())
            && p.selection.as_ref().is_some_and(|s| s.nodes == nodes)
        {
            return;
        }
        let (send, rx) = mpsc::channel();
        let active = Arc::new(());
        let mut tool = Tool::parts();
        tool.parts.as_mut().unwrap().selecting = Some((rx, active.clone()));
        let _ = self.sender.send(Request::Select {
            revision: self.revision.load(Ordering::Acquire),
            target: surface::Target::Call(nodes),
            send,
            active: Arc::downgrade(&active),
        });
        self.modeling = Some(tool);
    }
    pub fn selected_part(&self) -> Option<&Part> {
        self.modeling.as_ref()?.parts.as_ref()?.part()
    }
    pub fn part_target(&self, dimension: Option<&str>) -> Option<egui::Pos2> {
        self.modeling.as_ref()?.parts.as_ref()?.gizmo.target_position(dimension)
    }
    pub(in crate::native) fn part_view(&mut self, ui: &mut Ui) {
        let Some(tool) = self.modeling.as_mut() else {
            return;
        };
        let Some(p) = tool.parts.as_mut() else {
            return;
        };
        if let Some(event) = self.view.edit_part(ui, &mut p.gizmo)
            && !p.commit
        {
            self.prefs.follow = None;
            tool.event(event, ui.ctx(), self.revision.load(Ordering::Acquire), &self.sender);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_resolves_nested_calls_with_unicode_and_adjacent_statements() {
        let text = "// Ø\ntranslate([2,0,0]) cube(3);sphere(4);";
        let mut engine = Service::default();
        let mut ws = Workspace::scratch(text.into());
        let (model, outcome) = render(&mut engine, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
        for name in ["translate", "cube", "sphere"] {
            let nodes = call_at(&model.outline, text.find(name).unwrap()).unwrap();
            let s = engine.engine.select_again(&outcome, &nodes, &|| false);
            assert_eq!(s.parts.last().unwrap().place.name, name);
        }
        assert_eq!(call_at(&model.outline, 1), None);
    }
    #[test]
    fn move_and_resize_keep_the_leaf_selected_after_wrapping() {
        let mut engine = Service::default();
        let before = "// 工具\ncube(10);";
        let mut ws = Workspace::scratch(before.into());
        let (_, outcome) = render(&mut engine, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
        let selection = engine.engine.select(&outcome, [5., 1., 10.], [0., 0., 1.], &|| false);
        let depth = preferred(&selection).unwrap();
        let mut p = Parts { selection: Some(selection.clone()), ..Default::default() };
        p.choose(depth);
        let changes = vec![("Y".into(), 4.), ("Height".into(), 12.)];
        assert!(p.update(changes.clone(), false));
        assert!(!p.commit);
        assert!(!p.update(changes.clone(), true));
        assert!(p.commit);
        let draft = preview(
            &mut engine,
            &outcome,
            ws.job(Default::default()),
            Operation::Adjust(selection, depth, changes),
            &|| false,
        )
        .unwrap();
        assert_eq!(ws.target().editor.source(), before);
        let (next, depth) = draft.adjusted.clone().unwrap();
        let leaf = next.parts.iter().find(|p| p.depth == depth).unwrap();
        assert_eq!(leaf.place.name, "cube");
        assert_eq!(leaf.moves[1].value, 4.);
        assert_eq!(leaf.corners[7], [10., 14., 12.]);
        apply(&mut ws, draft).unwrap();
        assert!(ws.target().editor.source().contains("translate([0, 4, 0]) cube([10, 10, 12])"));
        assert_eq!(ws.target().editor.before_edit, [before]);
        p.cancel();
        assert!(!p.commit && p.values.is_empty());
    }
    #[test]
    fn selection_prefers_resize_and_keeps_formulas_read_only() {
        let mut engine = Service::default();
        for (text, name) in [("resize([10,10,10]) cube(5);", "resize"), ("w=10;cube([w,10,10]);", "cube")] {
            let mut ws = Workspace::scratch(text.into());
            let (_, outcome) = render(&mut engine, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
            let s = engine.engine.select(&outcome, [5., 1., 10.], [0., 0., 1.], &|| false);
            let p = s.parts.iter().find(|p| Some(p.depth) == preferred(&s)).unwrap();
            assert_eq!(p.place.name, name);
            if name == "cube" {
                assert!(p.sizes.iter().all(|h| h.name != "Width"));
                assert!(p.computed.iter().any(|(_, code)| code == "w"));
            }
        }
    }
}
