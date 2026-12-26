//! Preview a modeling edit against the render that supplied the picks.
use super::*;
use scad_engine::{Drawing, Shape2d};
use scad_engine::{EdgeForm, Outcome, PickedEdge};
use workbox_cad_ui::{EdgeSelection, Pen, Sketch, SurfaceHit};
mod parts;
use parts::Parts;
enum Operation {
    Adjust(scad_engine::Selection, usize, Vec<(String, f64)>),
    Blend(EdgeForm, f64, Vec<PickedEdge>),
    Sketch(SurfaceHit, Drawing),
}

struct Draft {
    before: Arc<str>,
    after: String,
    calls: Vec<String>,
    geometry: Arc<Geometry>,
    adjusted: Option<(scad_engine::Selection, usize)>,
    hidden: Vec<Vec<usize>>,
}
type Reply = Result<Draft, String>;
pub(super) struct Query {
    pub revision: u64,
    input: JobInput,
    operation: Operation,
    active: std::sync::Weak<()>,
    send: mpsc::Sender<Reply>,
}
fn preview(
    engine: &mut Service,
    original: &Outcome,
    mut input: JobInput,
    operation: Operation,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Reply {
    let file = original.program.files().next().ok_or("Run the model again.")?;
    if file.text.as_ref() != input.text {
        return Err("The source changed. Run the model again.".into());
    }
    let cut = matches!(&operation,Operation::Sketch(_,drawing) if drawing.is_cut);
    let mut next = None;
    let change = match operation {
        Operation::Adjust(selection, depth, values) => {
            let (change, nodes) = engine.engine.adjust(original, &selection, depth, &values)?;
            let moved = nodes.len() - selection.nodes.len();
            if moved > 0
                && let Some(at) = selection.parts.iter().find(|p| p.depth == depth).and_then(|p| p.translation_depth())
            {
                for hidden in &mut input.settings.hidden {
                    if hidden.starts_with(&selection.nodes[..at]) {
                        hidden.insert(at, 0);
                    }
                }
            }
            next = Some((nodes, depth + moved));
            change
        }
        Operation::Blend(form, size, picks) => {
            if !size.is_finite() || size <= 0. {
                return Err("Enter a positive size.".into());
            }
            engine.engine.blend_edges(original, (form, size), &picks, cancel)?
        }
        Operation::Sketch(hit, drawing) => engine.engine.draw(original, (hit.point, hit.normal), &drawing, cancel)?,
    };
    if change.path != file.path {
        return Err("Open the file that contains the feature.".into());
    }
    let after = change.apply(&input.text);
    // Wrapping statements invalidates outline paths. Compare the same visible objects.
    let restore = cut && !input.settings.hidden.is_empty();
    if next.is_none() {
        input.settings.hidden.clear();
    }
    let hidden = input.settings.hidden.clone();
    let baseline = if restore { Some(render(engine, input.clone(), cancel, &mut Log::default())?.1) } else { None };
    input.text = after.clone();
    let mut log = Log::default();
    let (model, outcome) = render(engine, input, cancel, &mut log).map_err(|e| log.first_error().unwrap_or(e))?;
    if cut {
        Service::validate_cut(baseline.as_ref().unwrap_or(original), &outcome)?;
    }
    let old = original.program.files().skip(1);
    if !old.map(|f| (&f.path, &f.text)).eq(outcome.program.files().skip(1).map(|f| (&f.path, &f.text))) {
        return Err("An included file changed. Run the model again.".into());
    }
    let adjusted = next.map(|(nodes, depth)| (engine.engine.select_again(&outcome, &nodes, cancel), depth));
    Ok(Draft { adjusted, hidden, before: file.text.clone(), after, calls: change.calls, geometry: model.geometry })
}
impl Query {
    pub fn compute(self, engine: &mut Service, original: &Outcome, live: &AtomicU64) {
        let cancelled = || live.load(Ordering::Acquire) != self.revision || self.active.strong_count() == 0;
        if !cancelled() {
            let result = preview(engine, original, self.input, self.operation, &cancelled);
            if !cancelled() {
                let _ = self.send.send(result);
            }
        }
    }
}
fn best_fit(message: &str) -> Option<f64> {
    let value = message
        .split_once("largest that fits is ")
        .map(|(_, x)| x)
        .or_else(|| message.split_once(", but ")?.1.strip_suffix(" fits"))?;
    value.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.)
}
pub(super) struct Tool {
    pub selection: EdgeSelection,
    parts: Option<Parts>,
    pub sketch: Option<Sketch>,
    cut: bool,
    form: EdgeForm,
    size: f64,
    deadline: Option<Instant>,
    pending: Option<(mpsc::Receiver<Reply>, Arc<()>)>,
    draft: Option<Draft>,
    error: Option<String>,
}
impl Default for Tool {
    fn default() -> Self {
        Self {
            selection: Default::default(),
            parts: None,
            sketch: None,
            cut: false,
            form: EdgeForm::Fillet,
            size: 1.,
            deadline: None,
            pending: None,
            draft: None,
            error: None,
        }
    }
}
impl Tool {
    pub fn new(sketch: bool) -> Self {
        if sketch { Self { sketch: Some(Default::default()), size: 5., ..Default::default() } } else { Self::default() }
    }
    fn has_input(&self) -> bool {
        if let Some(p) = &self.parts {
            return !p.values.is_empty();
        }
        if let Some(s) = &self.sketch { !s.shapes.is_empty() } else { self.selection.picks().next().is_some() }
    }
    pub fn changed(&mut self, ctx: &egui::Context) {
        self.pending = None;
        self.draft = None;
        self.error = None;
        self.selection.clear_preview();
        if let Some(s) = &mut self.sketch {
            s.clear_preview();
        }
        self.deadline = self
            .has_input()
            .then(|| Instant::now() + Duration::from_millis(if self.parts.is_some() { 0 } else { 150 }));
        ctx.request_repaint();
    }
    fn poll(&mut self, gpu: &RenderState) {
        let Some((rx, _)) = &self.pending else {
            return;
        };
        let reply = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("The preview stopped. Run the model again.".into()),
        };
        self.pending = None;
        match reply.and_then(|draft| {
            if let Some(p) = &mut self.parts {
                p.gizmo.preview(gpu, draft.geometry.clone())?;
                if let Some((selection, depth)) = &draft.adjusted {
                    p.gizmo.part = selection.parts.iter().find(|part| part.depth == *depth).cloned();
                }
            } else if let Some(s) = &mut self.sketch {
                s.preview(gpu, draft.geometry.clone())?;
            } else {
                self.selection.preview(gpu, draft.geometry.clone())?;
            }
            Ok(draft)
        }) {
            Ok(draft) => self.draft = Some(draft),
            Err(e) => {
                if let Some(p) = &mut self.parts {
                    p.cancel();
                }
                self.error = Some(e)
            }
        }
    }
}
fn apply(ws: &mut Workspace, draft: Draft) -> Result<(), String> {
    if ws.target().editor.source() != draft.before.as_ref() {
        return Err("The source changed. Try the edit again.".into());
    }
    ws.active = ws.main();
    let doc = ws.current_mut();
    let editor = &mut doc.editor;
    editor.before_edit.push(std::mem::replace(&mut editor.source, draft.after));
    editor.selection = None;
    editor.suggestions = Default::default();
    editor.message.clear();
    doc.custom.invalidate();
    Ok(())
}
impl Workbench {
    pub fn modeling_calls(&self) -> Option<&[String]> {
        self.modeling.as_ref()?.draft.as_ref().map(|d| d.calls.as_slice())
    }
    pub(super) fn modeling_bar(&mut self, ui: &mut Ui, gpu: &RenderState) {
        let Some(tool) = &mut self.modeling else {
            return;
        };
        if tool.parts.is_some() && self.current.is_none() {
            return;
        }
        tool.poll(gpu);
        let mut close = false;
        let mut commit = false;
        let mut hint = None;
        let mut part_hint = None;
        if tool.parts.is_some() {
            (close, commit, part_hint) = tool.part_bar(ui, &mut self.workspace);
        } else if let Some(s) = &mut tool.sketch {
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                if s.face().is_some() {
                    for (kind, name) in
                        [(Pen::Rectangle, "Rectangle"), (Pen::Circle, "Circle"), (Pen::Outline, "Outline")]
                    {
                        let on = s.pen() == Some(kind);
                        if ui.selectable_label(on, name).clicked() {
                            s.start((!on).then_some(kind));
                        }
                    }
                }
                if !s.shapes.is_empty() && Icon::Undo2.tool(ui, "Remove the last shape").clicked() {
                    s.shapes.pop();
                    changed = true;
                }
                close = Icon::X.tool(ui, "Close").clicked();
            });
            if let Some(last) = s.shapes.last_mut() {
                ui.horizontal_wrapped(|ui| {
                    changed |= fields(ui, last);
                });
                ui.horizontal_wrapped(|ui| {
                    changed |= ui.selectable_value(&mut tool.cut, false, "Add").changed();
                    changed |= ui.selectable_value(&mut tool.cut, true, "Cut").changed();
                    changed |= field(ui, if tool.cut { "Depth" } else { "Height" }, &mut tool.size, true);
                    commit = ui.add_enabled(!changed && tool.draft.is_some(), egui::Button::new("Apply")).clicked();
                });
            }
            hint = s.problem.or_else(|| match s.pen() {
                Some(Pen::Rectangle) => Some("Press at a corner and drag to the opposite one."),
                Some(Pen::Circle) => Some("Press at the center and drag to the edge."),
                Some(Pen::Outline) => {
                    Some("Click the corners. Click the first one again or press Enter to close the outline.")
                }
                None if s.face().is_none() => Some("Click a flat face to draw on it."),
                None if s.shapes.is_empty() => Some("Choose what to draw."),
                _ => None,
            });
            if changed {
                tool.changed(ui.ctx());
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                let mut changed = ui.selectable_value(&mut tool.form, EdgeForm::Fillet, "Fillet").changed();
                changed |= ui.selectable_value(&mut tool.form, EdgeForm::Chamfer, "Chamfer").changed();
                ui.label(if tool.form == EdgeForm::Fillet { "Radius" } else { "Distance" });
                let size =
                    ui.add(egui::DragValue::new(&mut tool.size).speed(0.1).range(0.001..=f64::INFINITY).suffix(" mm"));
                if changed || size.changed() {
                    tool.changed(ui.ctx());
                }
                commit = ui.add_enabled(tool.draft.is_some(), egui::Button::new("Apply")).clicked()
                    || (size.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                close = Icon::X.tool(ui, "Close").clicked();
            });
        }
        if let Some(e) = &tool.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
            if let Some(best) = best_fit(e)
                && ui.link(format!("Use {best}")).clicked()
            {
                tool.size = best;
                tool.changed(ui.ctx());
            }
        } else if tool.parts.is_some() {
            // Keep the picking projection fixed as a drag replaces help with live code.
            let preview = part_hint.is_none() && tool.draft.is_some();
            let text = part_hint
                .or_else(|| tool.draft.as_ref().map(|d| d.calls.join(" ")))
                .unwrap_or_else(|| "Computing the preview…".into());
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 20.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let caption = egui::RichText::new(&text);
                    ui.add(egui::Label::new(if preview { caption.monospace() } else { caption }).truncate())
                        .on_hover_text(text);
                },
            );
        } else if let Some(hint) = hint {
            ui.label(hint);
        } else if let Some(draft) = &tool.draft {
            ui.monospace(draft.calls.join(" "));
        } else if tool.has_input() {
            ui.label("Computing the preview…");
        } else {
            ui.label("Click the edges to round. Click one again to leave it out.");
        }
        if close {
            self.modeling = None;
        } else if commit && let Some(draft) = tool.draft.take() {
            let moving = tool.parts.as_ref().is_some_and(|p| p.gizmo.moving);
            let next = draft.adjusted.clone().map(|(s, mut depth)| {
                if let Some(p) = &tool.parts
                    && let Some(target) = p.choose_after
                {
                    let offset = depth.saturating_sub(p.depth);
                    let at = p
                        .selection
                        .as_ref()
                        .and_then(|sel| sel.parts.iter().find(|item| item.depth == p.depth))
                        .and_then(|item| item.translation_depth());
                    depth = target + if at.is_some_and(|at| target > at) { offset } else { 0 };
                }
                (s, depth)
            });
            let hidden = draft.hidden.clone();
            self.modeling = None;
            match apply(&mut self.workspace, draft) {
                Ok(()) => {
                    self.controls.nav.hidden = hidden;
                    let preview = self.controls.preview;
                    self.schedule(Duration::ZERO);
                    self.controls.preview = preview;
                    if let Some((selection, depth)) = next {
                        self.modeling = Some(Tool::resume(selection, depth, moving));
                    }
                }
                Err(e) => self.file_error = Some(e),
            }
            ui.ctx().request_repaint();
        } else if let Some(deadline) = tool.deadline {
            if Instant::now() < deadline {
                ui.ctx().request_repaint_after(deadline.saturating_duration_since(Instant::now()));
                return;
            }
            tool.deadline = None;
            let (send, receive) = mpsc::channel();
            let active = Arc::new(());
            let query = Query {
                revision: self.revision.load(Ordering::Acquire),
                input: JobInput { libraries: libraries::root(), ..self.workspace.job(self.controls.settings()) },
                operation: if let Some(p) = &tool.parts {
                    let Some(selection) = &p.selection else { return };
                    Operation::Adjust(selection.clone(), p.depth, p.values.clone())
                } else if let Some(s) = &tool.sketch {
                    let Some((hit, drawing)) = s.drawing_request(tool.size, tool.cut) else { return };
                    Operation::Sketch(hit, drawing)
                } else {
                    Operation::Blend(tool.form, tool.size, tool.selection.picks().cloned().collect())
                },
                active: Arc::downgrade(&active),
                send,
            };
            if self.sender.send(Request::Model(Box::new(query))).is_ok() {
                tool.pending = Some((receive, active));
            } else {
                if let Some(p) = &mut tool.parts {
                    p.cancel();
                }
                tool.error = Some("The SCAD worker stopped.".into());
            }
        }
    }
}

fn field(ui: &mut Ui, label: &str, value: &mut f64, positive: bool) -> bool {
    let title = ui.label(label);
    let mut widget = egui::DragValue::new(value).speed(0.1).max_decimals(6);
    if positive {
        widget = widget.range(0.000001..=f64::INFINITY);
    }
    ui.add(widget).labelled_by(title.id).changed()
}
fn fields(ui: &mut Ui, shape: &mut Shape2d) -> bool {
    match shape {
        Shape2d::Circle { center: [x, y], radius } => {
            field(ui, "X", x, false) | field(ui, "Y", y, false) | field(ui, "Radius", radius, true)
        }
        Shape2d::Rectangle(a, b) => {
            let mut width = b[0] - a[0];
            let mut length = b[1] - a[1];
            let changed = field(ui, "X", &mut a[0], false)
                | field(ui, "Y", &mut a[1], false)
                | field(ui, "Width", &mut width, true)
                | field(ui, "Length", &mut length, true);
            if changed {
                *b = [a[0] + width, a[1] + length];
            }
            changed
        }
        Shape2d::Polygon(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_neighbor_does_not_mask_a_valid_cut() {
        let mut engine = Service::default();
        let mut ws = Workspace::scratch("union(){cube(10);translate([20,0,0]) cube(10);}".into());
        let whole = build(&mut engine, ws.job(Default::default()), &|| false).unwrap();
        let parent = &whole.outline[0];
        let settings = RunSettings {
            hidden: vec![[parent.nodes.clone(), parent.children[1].nodes.clone()].concat()],
            ..Default::default()
        };
        let (_, before) = render(&mut engine, ws.job(settings.clone()), &|| false, &mut Log::default()).unwrap();
        let hit = SurfaceHit { point: [5., 1., 10.], normal: [0., 0., 1.] };
        let drawing = Drawing { shapes: vec![Shape2d::Rectangle([2., 2.], [5., 5.])], height: 2., is_cut: true };
        let draft =
            preview(&mut engine, &before, ws.job(settings), Operation::Sketch(hit, drawing), &|| false).unwrap();
        let Geometry::Solid(m) = draft.geometry.as_ref() else { panic!() };
        assert!((m.volume() - 1982.).abs() < 1e-6);
    }
    #[test]
    fn sketch_preview_adds_or_cuts_and_rejects_a_refilled_cut() {
        let mut engine = Service::default();
        let hit = SurfaceHit { point: [5., 1., 10.], normal: [0., 0., 1.] };
        let mut run = |text: &str, is_cut| {
            let mut ws = Workspace::scratch(text.into());
            let (_, before) = render(&mut engine, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
            let drawing = Drawing { shapes: vec![Shape2d::Rectangle([2., 2.], [5., 5.])], height: 2., is_cut };
            let draft =
                preview(&mut engine, &before, ws.job(Default::default()), Operation::Sketch(hit, drawing), &|| false)?;
            assert!(!ws.dirty());
            let Geometry::Solid(m) = draft.geometry.as_ref() else { panic!() };
            let volume = m.volume();
            apply(&mut ws, draft)?;
            assert!(ws.target().editor.source().contains("sketch()"));
            assert_eq!(ws.target().editor.before_edit, [text]);
            Ok::<_, String>(volume)
        };
        assert!((run("cube(10);", false).unwrap() - 1018.).abs() < 1e-6);
        assert!((run("cube(10);", true).unwrap() - 982.).abs() < 1e-6);
        assert!(
            run("cube(10); translate([0,0,5])cube([10,10,5]);", true)
                .unwrap_err()
                .starts_with("The cut changes nothing")
        );
    }
    #[test]
    fn preview_both_forms_then_edit_only_the_original_draft() {
        let mut engine = Service::default();
        let source = "// 工具\ncube(10);";
        let picks = [PickedEdge { points: vec![[0., 0., 10.], [10., 0., 10.]], convex: true }];
        for form in [EdgeForm::Fillet, EdgeForm::Chamfer] {
            let mut ws = Workspace::scratch(source.into());
            let job = || RunSettings { preview: true, ..Default::default() };
            let (_, before) = render(&mut engine, ws.job(job()), &|| false, &mut Log::default()).unwrap();
            let draft =
                preview(&mut engine, &before, ws.job(job()), Operation::Blend(form, 1., picks.to_vec()), &|| false)
                    .unwrap();
            assert_eq!(ws.target().editor.source(), source);
            assert!(draft.after.contains(form.module()));
            let Geometry::Solid(m) = draft.geometry.as_ref() else { panic!() };
            assert!(m.volume().abs() < 1000.);
            apply(&mut ws, draft).unwrap();
            assert!(ws.dirty());
            assert_eq!(ws.target().editor.before_edit, [source]);
            assert!(
                preview(&mut engine, &before, ws.job(job()), Operation::Blend(form, 1., picks.to_vec()), &|| false)
                    .is_err()
            );
        }
        assert_eq!(best_fit("The largest that fits is 4.99"), Some(4.99));
        assert_eq!(best_fit("Failed, but 4.5 fits"), Some(4.5));
    }
}
