//! Inspect the exact evaluation that produced the visible mesh.
use super::*;
use scad_engine::{Outcome, Place};
use workbox_cad_ui::SurfaceHit;

pub(super) struct Location {
    pub place: Place,
    pub source: Arc<str>,
}

fn trace(engine: &Service, outcome: &Outcome, hit: SurfaceHit, cancelled: &(dyn Fn() -> bool + Sync)) -> Vec<Location> {
    engine
        .engine
        .trace(outcome, hit.point, hit.normal, cancelled)
        .into_iter()
        .filter_map(|place| {
            let file = outcome.program.files().find(|f| f.path == place.path)?;
            Some(Location { place, source: file.text.clone() })
        })
        .collect()
}

pub(super) enum Target {
    Hit(SurfaceHit),
    Call(Vec<usize>),
}
pub(super) enum Request {
    Font(Vec<u8>),
    Render(Box<JobInput>),
    Model(Box<modeling::Query>),
    Select { revision: u64, target: Target, send: mpsc::Sender<scad_engine::Selection>, active: std::sync::Weak<()> },
    Trace { revision: u64, hit: SurfaceHit, send: mpsc::Sender<Vec<Location>>, active: std::sync::Weak<()> },
}

pub(super) fn worker(
    ctx: egui::Context,
    live: Arc<AtomicU64>,
    requests: mpsc::Receiver<Request>,
    results: mpsc::Sender<(u64, Output, Log)>,
) {
    let mut engine = Service::default();
    let mut rendered = None;
    while let Ok(request) = requests.recv() {
        match request {
            Request::Font(bytes) => {
                engine.engine.fonts_mut().add(bytes);
            }
            Request::Render(input) => {
                let revision = input.revision;
                let cancelled = || live.load(Ordering::Acquire) != revision;
                if cancelled() {
                    continue;
                }
                rendered = None;
                let mut log = Log::default();
                let result = render(&mut engine, *input, &cancelled, &mut log).map(|(model, outcome)| {
                    rendered = Some((revision, outcome));
                    model
                });
                if cancelled() {
                    continue;
                }
                if results.send((revision, result, log)).is_err() {
                    break;
                }
            }
            Request::Select { revision, target, send, active } => {
                let cancelled = || live.load(Ordering::Acquire) != revision || active.strong_count() == 0;
                if let Some((id, outcome)) = &rendered
                    && *id == revision
                    && !cancelled()
                {
                    let found = match target {
                        Target::Hit(hit) => engine.engine.select(outcome, hit.point, hit.normal, &cancelled),
                        Target::Call(nodes) => engine.engine.select_again(outcome, &nodes, &cancelled),
                    };
                    if !cancelled() {
                        let _ = send.send(found);
                    }
                }
            }
            Request::Model(query) => {
                if let Some((id, outcome)) = &rendered
                    && *id == query.revision
                {
                    query.compute(&mut engine, outcome, &live);
                }
            }
            Request::Trace { revision, hit, send, active } => {
                let cancelled = || live.load(Ordering::Acquire) != revision || active.strong_count() == 0;
                if cancelled() {
                    continue;
                }
                if let Some((id, outcome)) = &rendered
                    && *id == revision
                {
                    let locations = trace(&engine, outcome, hit, &cancelled);
                    if !cancelled() {
                        let _ = send.send(locations);
                    }
                }
            }
        }
        ctx.request_repaint();
    }
}

#[derive(Default)]
pub(super) struct Inspector {
    pending: Option<(mpsc::Receiver<Vec<Location>>, Arc<()>)>,
    places: Option<Vec<Location>>,
    error: Option<String>,
}

impl Workbench {
    /// The call chain for the selected surface, outermost first.
    pub fn surface_calls(&self) -> impl Iterator<Item = &Place> {
        self.inspector.as_ref().and_then(|tool| tool.places.as_ref()).into_iter().flatten().map(|p| &p.place)
    }
    pub(super) fn inspect_face(&mut self, hit: SurfaceHit) {
        let (send, receive) = mpsc::channel();
        let active = Arc::new(());
        let revision = self.revision.load(Ordering::Acquire);
        let request = Request::Trace { revision, hit, send, active: Arc::downgrade(&active) };
        let mut tool = Inspector::default();
        if self.sender.send(request).is_ok() {
            tool.pending = Some((receive, active));
        } else {
            tool.error = Some("The SCAD worker stopped.".into());
        }
        self.inspector = Some(tool);
    }
    pub(super) fn surface_bar(&mut self, ui: &mut Ui) {
        let Some(tool) = &mut self.inspector else { return };
        let mut open = None;
        if let Some((rx, _)) = &tool.pending {
            match rx.try_recv() {
                Ok(places) => {
                    open = places.iter().rposition(|p| self.workspace.owns(p));
                    tool.places = Some(places);
                    tool.pending = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    tool.error = Some("Run the model again to find the source.".into());
                    tool.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(80)),
            }
        }
        let mut close = false;
        egui::ScrollArea::vertical().id_salt("surface-code").max_height(100.).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                close = ui.small_button("×").on_hover_text("Close surface code").clicked();
                if let Some(error) = &tool.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                if tool.pending.is_some() {
                    ui.spinner();
                    ui.label("Finding the source…");
                } else if let Some(places) = &tool.places {
                    if places.is_empty() {
                        ui.label("No source found for this surface. Run the model again.");
                    }
                    for (i, location) in places.iter().enumerate() {
                        let p = &location.place;
                        let own = self.workspace.owns(location);
                        let label = if p.name.is_empty() { format!("Line {}", p.line) } else { p.name.clone() };
                        let hint = format!("{} · line {}{}", p.path, p.line, if own { "" } else { " · library" });
                        if ui
                            .add_enabled(own, egui::Button::new(label))
                            .on_hover_text(&hint)
                            .on_disabled_hover_text(hint)
                            .clicked()
                        {
                            open = Some(i);
                        }
                    }
                } else if tool.error.is_none() {
                    ui.label("Click a surface to see the code that made it.");
                }
            });
        });
        if close {
            self.inspector = None;
        } else if let Some(i) = open
            && let Some(places) = &tool.places
        {
            tool.error = self.workspace.open_surface(&places[i]).err();
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOP: SurfaceHit = SurfaceHit { point: [5., 1., 1.], normal: [0., 0., 1.] };
    const PART: &str = "// 部品 🧰\nmodule block(){cube([2,2,1]);}";
    fn assembly() -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.scad");
        fs::write(&file, "include <part.scad>\ntranslate([4,0,0]) block();").unwrap();
        fs::write(dir.path().join("part.scad"), PART).unwrap();
        let ws = Workspace::open(dir.path(), Some(&file)).unwrap();
        (dir, ws)
    }
    #[test]
    fn trace_opens_deepest_call_and_keeps_the_assembly_pinned() {
        let (_dir, mut ws) = assembly();
        let mut service = Service::default();
        let (_, outcome) = render(&mut service, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
        let places = trace(&service, &outcome, TOP, &|| false);
        assert_eq!(places.iter().map(|p| p.place.name.as_str()).collect::<Vec<_>>(), ["translate", "block", "cube"]);
        ws.open_surface(&places[2]).unwrap();
        assert_eq!(ws.main(), 0);
        assert_eq!(ws.active, 1);
        let editor = &ws.current().editor;
        let range = editor.selection.clone().unwrap();
        assert_eq!(editor.source.chars().skip(range.start).take(range.len()).collect::<String>(), "cube");
        ws.open_surface(&places[0]).unwrap();
        assert_eq!(ws.active, 0);
        ws.docs[1].editor.source.push_str("// new draft");
        assert!(ws.open_surface(&places[2]).is_err());
        assert_eq!(ws.active, 0);
    }

    #[test]
    fn changed_include_never_opens_at_an_obsolete_byte_offset() {
        let (dir, mut ws) = assembly();
        let mut service = Service::default();
        let (_, outcome) = render(&mut service, ws.job(Default::default()), &|| false, &mut Log::default()).unwrap();
        fs::write(dir.path().join("part.scad"), "// shorter").unwrap();
        let places = trace(&service, &outcome, TOP, &|| false);
        assert!(ws.open_surface(places.last().unwrap()).is_err());
        assert_eq!(ws.docs.len(), 1);
    }

    #[test]
    fn surface_worker_traces_unsaved_geometry_and_ignores_expired_requests() {
        let ctx = egui::Context::default();
        let mut wb = Workbench::new(ctx.clone());
        wb.set_source("// 🧰\ntranslate([4,0,0]) cube([2,2,1]);".into());
        let revision = wb.revision.load(Ordering::Acquire);
        let mut job = wb.workspace.job(Default::default());
        job.revision = revision;
        wb.sender.send(Request::Render(Box::new(job))).unwrap();
        let (rev, result, _) = wb.replies.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(rev, revision);
        assert!(result.is_ok());
        let (send, rx) = mpsc::channel();
        wb.sender.send(Request::Trace { revision, hit: TOP, send, active: Default::default() }).unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(3)), Err(mpsc::RecvTimeoutError::Disconnected)));
        wb.inspect_face(TOP);
        let deadline = Instant::now() + Duration::from_secs(3);
        while wb.inspector.as_ref().unwrap().pending.is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
            ctx.run_ui(Default::default(), |ui| wb.surface_bar(ui)).textures_delta.clear();
        }
        let range = wb.workspace.current().editor.selection.clone().unwrap();
        assert_eq!(
            wb.workspace.current().editor.source.chars().skip(range.start).take(range.len()).collect::<String>(),
            "cube"
        );
        wb.edited();
        assert!(wb.inspector.is_none());
    }
}
