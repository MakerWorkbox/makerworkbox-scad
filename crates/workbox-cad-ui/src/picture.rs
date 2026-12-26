//! Render only the 3D scene and its guides into a private target. Never read the application window.
use super::*;
use egui_wgpu::{Renderer, RendererOptions, ScreenDescriptor, wgpu};
use std::time::Duration;

pub(super) struct Picture {
    pub pass: MeshPass,
    pub scene: Scene,
    pub scale: f32,
    pub background: egui::Color32,
}

/// Submitted on the UI thread so a later frame cannot replace the mesh uniforms mid-export.
pub struct Readback {
    buffer: wgpu::Buffer,
    device: wgpu::Device,
    submission: wgpu::SubmissionIndex,
    size: [u32; 2],
    stride: u32,
    bgra: bool,
}

impl SolidView {
    /// Copy the last displayed scene at its native pixel dimensions.
    pub fn picture(&self, gpu: &RenderState) -> Result<Readback, String> {
        let picture = self.picture.as_ref().ok_or("Show the model first.")?;
        picture.submit(gpu)
    }
}

fn layout(size: [u32; 2], max_dimension: u32, max_bytes: u64) -> Result<(u32, u64), String> {
    let [w, h] = size;
    if w == 0 || h == 0 || w.max(h) > max_dimension || w > u32::MAX / 4 - 256 {
        return Err("Invalid picture dimensions.".into());
    }
    let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let len = u64::from(stride) * u64::from(h);
    if len > max_bytes {
        return Err("Make the model pane smaller before exporting a picture.".into());
    }
    Ok((stride, len))
}
impl Picture {
    fn submit(&self, gpu: &RenderState) -> Result<Readback, String> {
        let (device, queue) = (&gpu.device, &gpu.queue);
        let format = gpu.target_format;
        if !self.pass.compatible_with(device, format) {
            return Err("The display changed. Refresh the model before exporting.".into());
        }
        let bgra = match format {
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb => true,
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb => false,
            _ => return Err("This display format does not support PNG export.".into()),
        };
        let [width, height] = self.scene.size;
        let limits = device.limits();
        let (stride, len) = layout(self.scene.size, limits.max_texture_dimension_2d, limits.max_buffer_size)?;
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let samples = self.pass.samples();
        let texture = |format, usage, sample_count| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Model picture"),
                size,
                mip_level_count: 1,
                sample_count,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = texture(format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, 1);
        let depth_format = wgpu::TextureFormat::Depth32Float;
        let depth = texture(depth_format, wgpu::TextureUsages::RENDER_ATTACHMENT, samples);
        let target = color.create_view(&Default::default());
        let msaa = (samples > 1)
            .then(|| texture(format, wgpu::TextureUsages::RENDER_ATTACHMENT, samples).create_view(&Default::default()));
        let mut renderer = Renderer::new(
            device,
            format,
            RendererOptions { msaa_samples: samples, depth_stencil_format: Some(depth_format), ..Default::default() },
        );
        let screen = ScreenDescriptor { size_in_pixels: self.scene.size, pixels_per_point: self.scale };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32) / self.scale);
        let ctx = egui::Context::default();
        let mut input = egui::RawInput { screen_rect: Some(rect), ..Default::default() };
        input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().native_pixels_per_point = Some(self.scale);
        let mut output = ctx.run_ui(input, |ui| {
            ui.painter().rect_filled(rect, 0., self.background);
            self.scene.paint(ui, rect, &self.pass);
        });
        let jobs = ctx.tessellate(output.shapes, output.pixels_per_point);
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                renderer.update_texture(device, queue, id, &delta);
            }
        }
        output.textures_delta.clear();
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa.as_ref().unwrap_or(&target),
                    resolve_target: msaa.as_ref().map(|_| &target),
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.create_view(&Default::default()),
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            renderer.render(&mut pass.forget_lifetime(), &jobs, &screen);
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Model picture pixels"),
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { bytes_per_row: Some(stride), ..Default::default() },
            },
            size,
        );
        commands.push(encoder.finish());
        let submission = queue.submit(commands);
        Ok(Readback { device: device.clone(), submission, buffer, size: self.scene.size, stride, bgra })
    }
}
fn unpack(mapped: &[u8], width: u32, stride: u32, bgra: bool) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(mapped.len() / stride as usize * width as usize * 4);
    for row in mapped.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..width as usize * 4]);
    }
    if bgra {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    pixels
}
impl Readback {
    /// Wait on a worker thread and return tightly packed RGBA pixels.
    pub fn rgba(self) -> Result<([u32; 2], Vec<u8>), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = self.buffer.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(self.submission),
                timeout: Some(Duration::from_secs(10)),
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(2)).map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
        let mapped = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let pixels = unpack(&mapped, self.size[0], self.stride, self.bgra);
        Ok((self.size, pixels))
    }
}
#[test]
fn odd_width_and_bgra_rows_preserve_channel_order() {
    assert_eq!(layout([129, 2], 1024, 1536).unwrap(), (768, 1536));
    assert!(layout([129, 2], 1024, 1535).is_err());
    assert!(layout([0, 5], 1024, 4096).is_err());
    let bytes = [1, 2, 3, 255, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0];
    assert_eq!(unpack(&bytes, 1, 8, true), [3, 2, 1, 255, 6, 5, 4, 255]);
    assert_eq!(unpack(&bytes, 1, 8, false), [1, 2, 3, 255, 4, 5, 6, 255]);
}

#[test]
#[ignore = "requires a graphics adapter"]
fn scene_picture_preserves_camera_grid_and_colour_without_ui() {
    let config = egui_wgpu::WgpuConfiguration::default();
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    let gpu = pollster::block_on(RenderState::create(&config, &instance, None, Default::default())).unwrap();
    let size = [319, 211];
    let mut camera = Camera::fit([-1., -1., 0.], [1., 1., 0.], size).unwrap();
    camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
    let mut pass =
        MeshPass::new(&gpu.device, gpu.target_format, &[[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]], &[0, 1, 2])
            .unwrap();
    pass.set_material([255, 0, 0]);
    let scene = Scene {
        camera,
        size,
        bed: None,
        options: ViewOptions { hide_grid: true, ..Default::default() },
        floor: 0.,
        dark: true,
    };
    let mut pic = Picture { pass, scene, scale: 1.5, background: egui::Color32::from_rgb(32, 38, 46) };
    let mut changed = gpu.clone();
    changed.target_format = wgpu::TextureFormat::Rgba16Float;
    assert!(matches!(pic.submit(&changed), Err(message) if message.contains("display changed")));
    let capture = |pic: &Picture| {
        let (dimensions, pixels) = pic.submit(&gpu).unwrap().rgba().unwrap();
        assert_eq!(dimensions, size);
        assert_eq!(pixels.len(), 319 * 211 * 4);
        pixels
    };
    let first = capture(&pic);
    let center = 4 * (105 * 319 + 159);
    assert!(first[center] > 150 && first[center + 1] == 0 && first[center + 2] == 0);
    for pixel in first.as_chunks::<4>().0 {
        // The only colours in this view are the triangle and the solid backdrop.
        assert!(pixel[1] == 0 && pixel[2] == 0 || *pixel == [32, 38, 46, 255], "{pixel:?}");
    }
    pic.scene.options.hide_grid = false;
    let grid = capture(&pic);
    assert_ne!(first, grid);
    pic.scene.options.hide_grid = true;
    pic.scene.camera.pan([400., 0.], 211);
    let shifted = capture(&pic);
    assert!(shifted.as_chunks::<4>().0.iter().all(|p| *p == [32, 38, 46, 255]));
}

#[test]
#[ignore = "requires a graphics adapter"]
fn multisample_edges_and_zoom_transition_are_stable() {
    let config = egui_wgpu::WgpuConfiguration::default();
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    let gpu = pollster::block_on(RenderState::create(&config, &instance, None, Default::default())).unwrap();
    let size = [480, 320];
    let mut camera = Camera::fit([-10., -10., 0.], [10., 10., 0.], size).unwrap();
    let mut pass = MeshPass::sampled(
        &gpu.device,
        gpu.target_format,
        &[[-10., -10., 0.], [10., -10., 0.], [0., 10., 0.]],
        &[0, 1, 2],
        &[[255, 0, 0, 255]],
        4,
    )
    .unwrap();
    let capture = |pic: &Picture| pic.submit(&gpu).unwrap().rgba().unwrap().1;
    let scene = Scene {
        camera,
        size,
        bed: None,
        options: ViewOptions { hide_grid: true, ..Default::default() },
        floor: 0.,
        dark: true,
    };
    let mut pic = Picture { pass: pass.clone(), scene, scale: 1., background: egui::Color32::from_rgb(43, 50, 59) };
    let first = capture(&pic);
    let partial = first.as_chunks::<4>().0.iter().filter(|p| p[1] > 0 && p[1] < 50).count();
    assert!(partial > 120, "Only {partial} antialiased pixels");
    assert!(first == capture(&pic), "Idle redraw changed the model");
    pass.set_style(workbox_viewport_gpu::Style::Outlines, &[[0, 1], [1, 2], [2, 0]]);
    pic.pass = pass;
    pic.scene.options.hide_grid = false;
    // Cross the 2 mm to 5 mm grid transition in very small steps.
    let mut previous = None::<Vec<u8>>;
    for frame in -3..=3 {
        let ideal = 3.5 + f64::from(frame) * 0.0001;
        let current = camera.focus_and_span().1 * 24. / f64::from(size[1]);
        camera.zoom(current / ideal);
        pic.scene.camera = camera;
        let next = capture(&pic);
        if let Some(prev) = previous {
            let changed = prev.iter().zip(&next).filter(|(a, b)| a.abs_diff(**b) > 8).count();
            eprintln!("Frame {frame}, channels changing by >8: {changed}");
            assert!(changed < 3000, "A small zoom step changed {changed} channels");
        }
        previous = Some(next);
    }
}
