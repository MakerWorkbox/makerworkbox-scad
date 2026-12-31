//! GPU evidence from the same application frame loop without a native window.
use super::*;
use egui_kittest::{Harness, wgpu::WgpuTestRenderer};
#[test]
#[ignore = "Explicit GPU capture pass"]
fn review_workspaces() {
    super::main().unwrap();
}

pub(super) fn capture(
    create: impl FnOnce(
        &eframe::CreationContext<'_>,
    ) -> Result<Desktop, Box<dyn std::error::Error + Send + Sync>>,
) {
    let root = PathBuf::from("target/ux-review");
    std::fs::create_dir_all(&root).unwrap();
    let gpu = egui_kittest::wgpu::create_render_state(
        egui_kittest::wgpu::default_wgpu_setup(),
        eframe::egui_wgpu::RendererOptions {
            depth_stencil_format: Some(eframe::wgpu::TextureFormat::Depth32Float),
            ..eframe::egui_wgpu::RendererOptions::PREDICTABLE
        },
    );
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280., 900.))
        .with_accessibility_check(false)
        .renderer(WgpuTestRenderer::from_render_state(gpu.clone()))
        .build_eframe(|cc| create(cc).unwrap());
    use egui_kittest::kittest::Queryable;
    let work = tempfile::tempdir().unwrap();
    let example = work.path().join("Example.mwb");
    project::save(&example, &project::Project::default()).unwrap();
    h.state_mut().files.pending = Some(Action::Path(example.clone()));
    h.run_steps(3);
    assert_eq!(h.state().title, "Example");
    let mut b = h.state().history.bin();
    b.width = 4;
    let id = h.state().history.revision();
    h.state_mut().history.edit(id, b).unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(2);
    assert!(!h.state().history.dirty());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run_steps(2);
    assert!(h.state().history.dirty());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run_steps(2);
    assert!(!h.state().history.dirty());
    assert_eq!(project::open(&example).unwrap().bin.width, 4);
    h.state_mut().files.pending = Some(Action::New);
    h.run_steps(3);
    for (i, tab) in [
        Tab::Home,
        Tab::Bins,
        Tab::Layout,
        Tab::Cuts,
        Tab::Cases,
        Tab::Labels,
        Tab::Baseplates,
        Tab::Queue,
        Tab::Scad,
    ]
    .into_iter()
    .enumerate()
    {
        shell::navigate(&h.ctx, tab);
        for _ in 0..40 {
            h.step();
            if h.state().tab == tab && (tab != Tab::Bins || h.state().solid.is_some()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(75));
        }
        assert_eq!(h.state().tab, tab);
        if tab == Tab::Bins {
            assert!(h.state().solid.is_some(), "{:?}", h.state().error);
        }
        h.run_steps(5);
        frame(&gpu, &h.ctx, h.output())
            .save(root.join(format!("{i}.png")))
            .unwrap();
        if tab == Tab::Bins {
            let snapping = workbox_cad_ui::Snapping::get(&h.ctx);
            let caption = if !snapping.grid {
                if snapping.shape {
                    "Shape snap"
                } else {
                    "Snap off"
                }
                .to_owned()
            } else if snapping.mm == 0. {
                "Snap · Auto".to_owned()
            } else {
                format!("Snap · {} mm", snapping.mm)
            };
            h.get_by_label(&caption).click();
            h.run_steps(4);
            h.get_by_label("Grid snap");
            h.get_by_label("Shape snap");
            if snapping.grid {
                h.get_by_label("5").click();
                h.run_steps(4);
                assert_eq!(workbox_cad_ui::Snapping::get(&h.ctx).mm, 5.);
            }
            frame(&gpu, &h.ctx, h.output())
                .save(root.join("snapping.png"))
                .unwrap();
            h.key_press(egui::Key::Escape);
            snapping.store(&h.ctx);
            h.run_steps(3);
            h.get_by_label("Cutaway").click();
            h.run_steps(5);
            frame(&gpu, &h.ctx, h.output())
                .save(root.join("cutaway.png"))
                .unwrap();
            h.get_by_label("Cutaway").click();
            h.run_steps(2);
            h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
            h.run_steps(4);
            h.get_by_label("Find tools and settings");
            frame(&gpu, &h.ctx, h.output())
                .save(root.join("find.png"))
                .unwrap();
            h.input_mut()
                .events
                .push(egui::Event::Text("puzzle".into()));
            h.run_steps(2);
            h.key_press(egui::Key::Enter);
            h.run_steps(4);
            assert_eq!(h.state().tab, Tab::Baseplates);
        }
    }
    if let Ok(name) = std::env::var("MWB_TEST_MODEL") {
        shell::navigate(&h.ctx, Tab::Gallery);
        h.run_steps(6);
        frame(&gpu, &h.ctx, h.output())
            .save(root.join("models.png"))
            .unwrap();
        h.get_by_role_and_label(egui::accesskit::Role::Button, name.as_str())
            .click();
        h.run_steps(4);
        assert_eq!(h.state().tab, Tab::Document);
        for _ in 0..120 {
            h.step();
            if h.state()
                .custom
                .as_ref()
                .is_some_and(customizer::Design::ready)
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(75));
        }
        assert!(
            h.state()
                .custom
                .as_ref()
                .is_some_and(customizer::Design::ready)
        );
        h.run_steps(4);
        frame(&gpu, &h.ctx, h.output())
            .save(root.join("local-model.png"))
            .unwrap();
        shell::navigate(&h.ctx, Tab::Scad);
        h.run_steps(6);
    }
    // Keep the previous model on screen while the new preview is unavailable.
    h.state_mut()
        .editor
        .set_source(include_str!("../../app/examples/files/parts-box.scad").into());
    for _ in 0..160 {
        h.step();
        if h.state().editor.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    h.run_steps(3);
    let original = h.state().editor.solid_size().unwrap();
    // Sample the floor grid above the lid in the fixed 1280 x 900 fixture.
    let grid =
        |image: &image::RgbaImage| image::imageops::crop_imm(image, 620, 255, 160, 80).to_image();
    let previous = grid(&frame(&gpu, &h.ctx, h.output()));
    h.get_by_label("Home");
    for width in [66., 72.] {
        h.state_mut()
            .editor
            .preview_parameters(
                &[("width".into(), customizer_runtime::Literal::Number(width))].into(),
            )
            .unwrap();
        assert!(h.state().editor.solid_size().is_none());
        h.step();
        frame(&gpu, &h.ctx, h.output())
            .save(root.join("scad-updating.png"))
            .unwrap();
        h.get_by_label("Home");
    }
    for _ in 0..160 {
        h.step();
        if h.state().editor.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
    assert!(h.state().editor.solid_size().unwrap()[0] > original[0]);
    h.run_steps(2);
    let updated = frame(&gpu, &h.ctx, h.output());
    updated.save(root.join("scad-updated.png")).unwrap();
    assert!(
        grid(&updated) == previous,
        "Width edit moved the camera or grid"
    );
    // Plain switching never imports a model. Explicit Build, edit, queue and return use one part.
    h.state_mut()
        .editor
        .set_source("width=8; // [1:20]\ncube(width);".into());
    h.run_steps(4);
    let count = h.state().history.project().models.len();
    h.get_by_label("Build model").click();
    h.run_steps(5);
    assert_eq!(h.state().tab, Tab::Document, "{:?}", h.state().error);
    let id = h
        .state()
        .history
        .project()
        .models
        .last()
        .unwrap()
        .id
        .clone();
    h.get_by_label("Add to queue").click();
    h.run_steps(2);
    h.get_by_label("Planner").click();
    h.run_steps(3);
    // The earlier property search opened the plate. Planner remembers that view.
    assert_eq!(h.state().tab, Tab::Baseplates);
    h.get_by_role_and_label(egui::Role::Tab, "Bins").click();
    h.run_steps(3);
    assert_eq!(h.state().tab, Tab::Layout);
    for _ in 0..100 {
        h.step();
        if !h.state().history.project().jobs.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let queue::Job::Scad { scad, .. } = &h.state().history.project().jobs[0] else {
        panic!()
    };
    assert_eq!(scad.model.as_ref().unwrap().id, id);
    assert_eq!(h.state().tab, Tab::Layout);
    h.get_by_label("Builder").click();
    h.run_steps(5);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("builder-part.png"))
        .unwrap();
    h.get_by_label("Export (1)").click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Queue);
    h.get_by_label("Open in Builder").click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Document);
    h.get_by_label("Edit SCAD").click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Scad);
    h.get_by_label("Build model").click();
    h.run_steps(5);
    assert_eq!(h.state().history.project().models.len(), count + 1);
    assert_eq!(h.state().history.project().models.last().unwrap().id, id);
    h.get_by_label("SCAD").click();
    h.run_steps(5);
    h.state_mut()
        .editor
        .preview_parameters(
            &[(
                "width".to_string(),
                customizer_runtime::Literal::Number(14.),
            )]
            .into(),
        )
        .unwrap();
    h.run_steps(4);
    h.get_by_label("Build model").click();
    h.run_steps(6);
    h.get_by_label("Replace part 1").click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Document);
    h.get_by_label("Export (1)").click();
    h.run_steps(5);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("export-linked.png"))
        .unwrap();
    h.get_by_label("Review update").click();
    for _ in 0..100 {
        h.step();
        if h.state().tab == Tab::Document
            && h.state()
                .custom
                .as_ref()
                .is_some_and(customizer::Design::ready)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    h.run_steps(4);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("review-queue.png"))
        .unwrap();
    h.get_by_label("Update queued copy").click();
    for _ in 0..100 {
        h.step();
        if h.state().tab == Tab::Queue {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("after-update.png"))
        .unwrap();
    assert_eq!(
        h.state().tab,
        Tab::Queue,
        "{:?}",
        h.state().custom.as_ref().map(|d| d.test_status())
    );
    let queue::Job::Scad { scad, .. } = &h.state().history.project().jobs[0] else {
        panic!()
    };
    assert_eq!(scad.size(), [14.; 3]);
    assert_eq!(scad.model.as_ref().unwrap().id, id);
    h.get_by_label("SCAD").click();
    h.run_steps(5);
    h.set_size(egui::vec2(780., 560.));
    h.run_steps(6);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("compact.png"))
        .unwrap();
    h.state_mut().editor.show_libraries();
    h.run_steps(6);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("libraries.png"))
        .unwrap();

    shell::navigate(&h.ctx, Tab::Layout);
    h.set_size(egui::vec2(560., 900.));
    h.run_steps(6);
    h.get_by_label("Edit layout").click();
    h.run_steps(4);
    h.get_by_label("Block cells").click();
    h.run_steps(5);
    h.get_by_label("Select empty cells to block or unblock them. Press Esc when done.");
    let mut plan = h.state().history.project().layout.clone();
    plan.reserved_cells.extend([[0, 0], [1, 0], [1, 1]]);
    h.state_mut().history.set_layout(plan).unwrap();
    h.run_steps(4);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("blocked-narrow.png"))
        .unwrap();
    h.set_size(egui::vec2(1280., 900.));
    h.run_steps(5);
    h.get_by_label("Split").click();
    h.run_steps(4);
    for _ in 0..80 {
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.step();
    }
    assert!(h.state().planner.ready());
    h.run_steps(4);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("blocked-split.png"))
        .unwrap();
    for axis in ["Half grid X", "Half grid Y"] {
        h.get_by_role_and_label(egui::Role::CheckBox, axis).click();
        h.run_steps(4);
    }
    assert_eq!(h.state().history.project().layout.half_grid, [true, true]);
    h.get_by_label("Add 0.5 × 0.5").click();
    h.run_steps(5);
    for _ in 0..100 {
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.step();
    }
    assert!(h.state().planner.ready());
    let plan = &h.state().history.project().layout;
    assert_eq!(plan.tiles[0].bin.units(), [0.5, 0.5]);
    assert_eq!(plan.tiles[0].start(), [5, 1]);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("half-grid.png"))
        .unwrap();
    h.state_mut().planner.clear_selection();
    h.state_mut()
        .history
        .set_layout(layout::Layout::for_case(hf::Case::Medium))
        .unwrap();
    h.run_steps(6);
    h.get_by_label("Add two half bins").click();
    h.run_steps(6);
    for _ in 0..100 {
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        h.step();
    }
    assert!(h.state().planner.ready());
    let plan = &h.state().history.project().layout;
    assert_eq!(plan.tiles.len(), 2);
    assert_eq!(plan.used_cells(), 1.);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("hf-pair.png"))
        .unwrap();
    h.get_by_label("Custom bin").click();
    h.run_steps(4);
    let at = |desktop: &Desktop, x: f32, y: f32| {
        let board = desktop.planner.board_rect.unwrap();
        let plan = &desktop.history.project().layout;
        let r = plan.regions()[0];
        let scale = board.width() / plan.area()[0] as f32;
        board.min + egui::vec2((x + 0.5) * r.pitch[0] as f32, (y + 0.5) * r.pitch[1] as f32) * scale
    };
    macro_rules! drag {
        ($x:expr,$y:expr,$u:expr,$v:expr) => {{
            let a = at(h.state(), $x, $y);
            let b = at(h.state(), $u, $v);
            h.hover_at(a);
            h.run_steps(2);
            h.drag_at(a);
            h.run_steps(2);
            h.hover_at(b);
            h.run_steps(2);
            h.drop_at(b);
            h.run_steps(3);
        }};
    }
    drag!(2., 0., 4., 0.);
    drag!(2., 1., 2., 2.);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("planner-paint.png"))
        .unwrap();
    h.get_all_by_label("Create bin").last().unwrap().click();
    h.run_steps(5);
    let original = (7 << 2) | (1 << 12) | (1 << 22);
    let mask = |desktop: &Desktop| {
        desktop
            .history
            .project()
            .layout
            .tiles
            .get(2)
            .and_then(|t| t.bin.shape)
    };
    assert_eq!(mask(h.state()), Some(original));
    drag!(3., 0., 6., 1.);
    assert_eq!(mask(h.state()), Some(original << 13));
    h.get_by_label("Edit cells").click();
    h.run_steps(3);
    drag!(6., 1., 7., 1.);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(3);
    h.get_all_by_label("Apply footprint")
        .last()
        .unwrap()
        .click();
    h.run_steps(4);
    assert_eq!(mask(h.state()), Some(original << 13));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(4);
    assert_eq!(mask(h.state()), Some(original));
    drag!(0., 0.25, 1., 0.25);
    assert_eq!(h.state().history.project().layout.tiles[1].start(), [3, 2]);
    for _ in 0..100 {
        h.step();
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(h.state().planner.ready());
    h.run_steps(5);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("planner-rearranged.png"))
        .unwrap();

    let mut blank = project::Project::new_drawer_project();
    blank
        .layout
        .tiles
        .push(layout::Tile::new(1, 1, blank.layout.new_bin(2, 1)));
    blank
        .layout
        .tiles
        .push(layout::Tile::new(2, 2, blank.layout.new_bin(1, 1)));
    blank.layout.tiles[0].name = "Bits".into();
    h.state_mut().history.load(blank.clone());
    h.state_mut().planner = layout_ui::Planner::default().with_split(true);
    h.run_steps(6);
    h.get_by_role_and_label(egui::Role::Tab, "Baseplate")
        .click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Baseplates);
    assert_eq!(h.state().history.project(), &blank);
    for _ in 0..120 {
        h.step();
        if h.state().plates.mesh.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(h.state().plates.mesh.is_some());
    h.run_steps(3);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("planner-plate.png"))
        .unwrap();
    h.get_by_role_and_label(egui::Role::Tab, "Bins").click();
    h.run_steps(6);
    assert_eq!(h.state().tab, Tab::Layout);
    assert_eq!(h.state().history.project(), &blank);
    macro_rules! click_cell {
        ($x:expr,$y:expr) => {{
            let pos = at(h.state(), $x, $y);
            h.hover_at(pos);
            h.run_steps(2);
            for pressed in [true, false] {
                h.input_mut().events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
                h.run_steps(2);
            }
        }};
    }
    click_cell!(1., 1.);
    h.get_by_label("Edit cells").click();
    h.run_steps(4);
    assert!(h.query_by_label("Block cells").is_none());
    click_cell!(1., 2.);
    assert!(!h.state().history.dirty());
    h.state_mut().files.pending = Some(files::Action::New);
    h.run_steps(4);
    h.get_by_label("Return to Planner");
    h.key_press(egui::Key::Escape);
    h.run_steps(5);
    assert!(
        h.state().planner.cell_history().is_some(),
        "Escape discarded the bin edit"
    );
    assert_eq!(h.state().history.project(), &blank);
    assert!(h.state().files.pending.is_none());
    h.state_mut().files.pending = Some(files::Action::New);
    h.run_steps(4);
    h.get_by_label("Return to Planner").click();
    h.run_steps(5);
    assert!(h.state().planner.cell_history().is_some());
    h.get_by_label("Apply footprint").click();
    h.run_steps(5);
    assert_eq!(
        h.state().history.project().layout.tiles[0].bin.grid_shape,
        [15, 15, 3, 3]
    );
    click_cell!(2., 2.);
    click_cell!(1., 2.);
    for _ in 0..120 {
        h.step();
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(h.state().planner.ready());
    h.run_steps(4);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("planner-shaped.png"))
        .unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(4);
    assert_eq!(h.state().history.project(), &blank);

    let drawer = project::Project::new_drawer_project();
    h.state_mut().history.load(drawer.clone());
    h.state_mut().planner = layout_ui::Planner::default().with_split(true);
    h.run_steps(6);
    h.get_by_role_and_label(egui::Role::ComboBox, "Layout system")
        .click();
    h.run_steps(5);
    h.get_by_label(hf::Case::Small.name()).click();
    h.run_steps(5);
    assert_eq!(
        h.state().history.project().layout,
        layout::Layout::case_preset(hf::Case::Small)
    );
    for _ in 0..120 {
        h.step();
        if h.state().planner.ready() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    assert!(h.state().planner.ready());
    h.run_steps(4);
    frame(&gpu, &h.ctx, h.output())
        .save(root.join("hf-small.png"))
        .unwrap();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run_steps(5);
    assert_eq!(h.state().history.project(), &drawer);
}

// The default test pass lacks the Depth32Float attachment used by the CAD callbacks.
fn frame(
    gpu: &eframe::egui_wgpu::RenderState,
    ctx: &egui::Context,
    output: &egui::FullOutput,
) -> image::RgbaImage {
    use eframe::wgpu::*;
    let device = &gpu.device;
    let ppp = ctx.pixels_per_point();
    let size = ctx.content_rect().size() * ppp;
    let [width, height] = [size.x, size.y].map(|n| n.round() as u32);
    let screen = eframe::egui_wgpu::ScreenDescriptor {
        pixels_per_point: ppp,
        size_in_pixels: [width, height],
    };
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let make = |format, usage| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let target = make(
        gpu.target_format,
        TextureUsages::COPY_SRC | TextureUsages::RENDER_ATTACHMENT,
    );
    let color = target.create_view(&Default::default());
    let depth = make(
        TextureFormat::Depth32Float,
        TextureUsages::RENDER_ATTACHMENT,
    )
    .create_view(&Default::default());
    let shapes = ctx.tessellate(output.shapes.clone(), ppp);
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut renderer = gpu.renderer.write();
    let mut commands = renderer.update_buffers(device, &gpu.queue, &mut encoder, &shapes, &screen);
    {
        let mut pass = encoder
            .begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &color,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(Operations {
                        load: LoadOp::Clear(1.),
                        store: StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            })
            .forget_lifetime();
        renderer.render(&mut pass, &shapes, &screen);
    }
    let stride = (width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(height) * u64::from(stride),
        usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout {
                bytes_per_row: Some(stride),
                ..Default::default()
            },
        },
        size,
    );
    commands.push(encoder.finish());
    let id = gpu.queue.submit(commands);
    let slice = buffer.slice(..);
    let (send, recv) = std::sync::mpsc::channel();
    slice.map_async(MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    let timeout = std::time::Duration::from_secs(10);
    device
        .poll(PollType::Wait {
            submission_index: Some(id),
            timeout: Some(timeout),
        })
        .unwrap();
    recv.recv_timeout(timeout).unwrap().unwrap();
    let mut pixels: Vec<u8> = slice
        .get_mapped_range()
        .unwrap()
        .chunks_exact(stride as usize)
        .flat_map(|row| row[..width as usize * 4].iter().copied())
        .collect();
    if matches!(
        gpu.target_format,
        TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
    ) {
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
    }
    image::RgbaImage::from_raw(width, height, pixels).unwrap()
}
