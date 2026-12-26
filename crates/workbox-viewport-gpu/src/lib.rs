//! Shared indexed mesh pass. Match color and Depth32Float sample counts.
use egui_wgpu::{
    CallbackResources, CallbackTrait,
    wgpu::{self, util::DeviceExt},
};
use std::sync::{Arc, Mutex};
use workbox_viewport::Camera;

mod marks;
pub use marks::Mark;
struct Layer {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    faces: Vec<([f32; 3], [u32; 3])>,
    last_direction: Mutex<Option<[f32; 3]>>,
}
impl Layer {
    // Approximate per-face depth by the centroid. Only rotations change the order.
    fn order(&self, queue: &wgpu::Queue, indices: &wgpu::Buffer, start: u32, direction: [f32; 3]) {
        let mut last = self.last_direction.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(direction) {
            return;
        }
        let [a, b, c] = direction;
        let mut by_depth: Vec<_> = self.faces.iter().map(|&([x, y, z], ids)| (a * x + b * y + c * z, ids)).collect();
        by_depth.sort_by(|a, b| a.0.total_cmp(&b.0));
        let sorted: Vec<_> = by_depth.into_iter().map(|(_, ids)| ids).collect();
        queue.write_buffer(indices, u64::from(start) * 4, bytemuck::cast_slice(&sorted));
        *last = Some(direction);
    }
}
fn shader_source(format: wgpu::TextureFormat) -> wgpu::ShaderSource<'static> {
    wgpu::ShaderSource::Wgsl(
        format!("const SRGB_TARGET:bool={};\n{}", format.is_srgb(), include_str!("mesh.wgsl")).into(),
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Shaded,
    Outlines,
    Wireframe,
}

#[derive(Clone)]
struct Lines {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    indices: wgpu::Buffer,
    count: u32,
}

/// Owned by one viewport. Retain across frames and recreate after a device change.
#[derive(Clone)]
pub struct MeshPass {
    device: wgpu::Device,
    format: wgpu::TextureFormat,
    samples: u32,
    style: Style,
    lines: Option<Lines>,
    marks: Option<marks::Overlay>,
    pipeline: wgpu::RenderPipeline,
    translucent: Option<Arc<Layer>>,
    opaque_end: u32,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    matrix: wgpu::Buffer,
    plane: [f32; 4],
    material: [f32; 4],
    cut: Option<(wgpu::Buffer, u32, u32)>,
    cut_lines: Option<(wgpu::RenderPipeline, wgpu::BindGroup)>,
    group: wgpu::BindGroup,
}

pub const DEFAULT_MATERIAL: [u8; 4] = [74, 163, 168, 255];

struct Packed {
    vertices: Vec<[u32; 4]>,
    indices: Vec<u32>,
    opaque_end: u32,
}

/// Keep the original vertex numbers for wireframe and outline indices. Split
/// shared vertices only at material seams so adjacent faces stay flat-colored.
fn pack(
    positions: &[[f32; 3]],
    indices: &[u32],
    colors: &[impl Copy + Into<Option<[u8; 4]>>],
) -> Result<Packed, &'static str> {
    if !colors.is_empty() && colors.len() != indices.len() / 3 {
        return Err("Expected one color per triangle.");
    }
    let mut vertices: Vec<_> = positions.iter().map(|&[x, y, z]| [x.to_bits(), y.to_bits(), z.to_bits(), 0]).collect();
    let mut splits = std::collections::HashMap::new();
    let mut opaque = Vec::with_capacity(indices.len());
    let mut translucent = Vec::new();
    for (i, face) in indices.as_chunks::<3>().0.iter().enumerate() {
        // Zero alpha with nonzero red tags a material supplied by the view.
        // Real transparent faces are omitted. All-zero vertices are section caps.
        let (color, target) = match colors.get(i).copied().and_then(Into::into) {
            None => (u32::from_ne_bytes([255, 0, 0, 0]), &mut opaque),
            Some([_, _, _, 0]) => continue,
            Some(rgba) => (u32::from_ne_bytes(rgba), if rgba[3] == 255 { &mut opaque } else { &mut translucent }),
        };
        for &id in face {
            let v = &mut vertices[id as usize];
            if v[3] == 0 || v[3] == color {
                v[3] = color;
                target.push(id);
            } else {
                let [x, y, z, _] = *v;
                let next = u32::try_from(vertices.len()).map_err(|_| "Too many colored vertices.")?;
                target.push(*splits.entry((id, color)).or_insert_with(|| {
                    vertices.push([x, y, z, color]);
                    next
                }));
            }
        }
    }
    let opaque_end = opaque.len() as u32;
    opaque.extend(translucent);
    Ok(Packed { vertices, indices: opaque, opaque_end })
}
impl MeshPass {
    pub fn compatible_with(&self, device: &wgpu::Device, format: wgpu::TextureFormat) -> bool {
        self.device == *device && self.format == format
    }

    /// Positions are in millimeters. Each three consecutive indices form a triangle.
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Result<Self, &'static str> {
        Self::colored(device, format, positions, indices, &[])
    }

    /// Supply one sRGB RGBA value per face or an empty slice for the default material.
    pub fn colored(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        positions: &[[f32; 3]],
        indices: &[u32],
        colors: &[[u8; 4]],
    ) -> Result<Self, &'static str> {
        Self::materials(device, format, positions, indices, colors)
    }
    pub fn set_material(&mut self, [r, g, b]: [u8; 3]) {
        self.material = [r, g, b, 255].map(|c| f32::from(c) / 255.);
    }
    pub fn materials(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        positions: &[[f32; 3]],
        indices: &[u32],
        colors: &[impl Copy + Into<Option<[u8; 4]>>],
    ) -> Result<Self, &'static str> {
        Self::sampled(device, format, positions, indices, colors, 1)
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn sampled(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        positions: &[[f32; 3]],
        indices: &[u32],
        colors: &[impl Copy + Into<Option<[u8; 4]>>],
        samples: u32,
    ) -> Result<Self, &'static str> {
        if !matches!(samples, 1 | 4) {
            return Err("Expected one or four samples.");
        }
        if indices.is_empty()
            || !indices.len().is_multiple_of(3)
            || indices.iter().any(|&i| i as usize >= positions.len())
            || positions.iter().flatten().any(|v| !v.is_finite())
        {
            return Err("Expected finite positions and valid triangle indices.");
        }
        u32::try_from(indices.len()).map_err(|_| "Too many triangles.")?;
        let packed = pack(positions, indices, colors)?;
        let count = packed.indices.len() as u32;
        let opaque_end = packed.opaque_end;
        if (packed.vertices.len() as u64) * 16 > device.limits().max_buffer_size
            || u64::from(count) * 4 > device.limits().max_buffer_size
        {
            return Err("Model exceeds the GPU buffer limit.");
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Workbench shading"),
            source: shader_source(format),
        });
        let make_pipeline = |blend: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Workbench mesh"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Unorm8x4],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("shade"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!blend),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                primitive: Default::default(),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                multiview_mask: None,
                cache: None,
            })
        };
        let buffer = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
        };
        let vertices = buffer(bytemuck::cast_slice(&packed.vertices), wgpu::BufferUsages::VERTEX);
        let indices = buffer(
            bytemuck::cast_slice(if count == 0 { &[0u32][..] } else { &packed.indices }),
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        );
        let matrix = buffer(&[0; 112], wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
        let bind = |pipeline: &wgpu::RenderPipeline| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: matrix.as_entire_binding() }],
            })
        };
        let pipeline = make_pipeline(false);
        let group = bind(&pipeline);
        let translucent = (opaque_end < count).then(|| {
            let p = make_pipeline(true);
            let g = bind(&p);
            let faces = packed.indices[opaque_end as usize..]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&ids| {
                    let center = std::array::from_fn(|axis| {
                        ids.iter().map(|&i| f32::from_bits(packed.vertices[i as usize][axis]) / 3.).sum()
                    });
                    (center, ids)
                })
                .collect();
            Arc::new(Layer { pipeline: p, group: g, faces, last_direction: Mutex::new(None) })
        });
        Ok(Self {
            translucent,
            opaque_end,
            device: device.clone(),
            format,
            samples,
            style: Style::Shaded,
            lines: None,
            marks: None,
            pipeline,
            vertices,
            indices,
            count,
            matrix,
            plane: [0.; 4],
            material: DEFAULT_MATERIAL.map(|v| f32::from(v) / 255.),
            cut: None,
            cut_lines: None,
            group,
        })
    }

    pub fn shows_cut_face(&self) -> bool {
        self.cut.is_some() && self.style != Style::Wireframe
    }

    pub fn style(&self) -> Style {
        self.style
    }

    /// Reuse the shaded vertex buffer. Only generate line indices when requested.
    pub fn set_style(&mut self, style: Style, edges: &[[u32; 2]]) {
        self.style = style;
        self.lines = None;
        if edges.is_empty() || style == Style::Shaded {
            return;
        }
        let (pipeline, group) = self.line_pipeline(style);
        let indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(edges),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.lines = Some(Lines { pipeline, group, indices, count: edges.len() as u32 * 2 });
    }

    fn line_pipeline(&self, style: Style) -> (wgpu::RenderPipeline, wgpu::BindGroup) {
        let device = &self.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("View edges"),
            source: shader_source(self.format),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("View edges"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("edge_vertex"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Unorm8x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if style == Style::Wireframe { "wire" } else { "outline" }),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: self.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::LineList, ..Default::default() },
            multisample: wgpu::MultisampleState { count: self.samples, ..Default::default() },
            multiview_mask: None,
            cache: None,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: self.matrix.as_entire_binding() }],
        });
        (pipeline, group)
    }

    /// Clip the original mesh to the positive half-space. The cut uses the
    /// same camera and depth buffer without replacing the model's vertices.
    pub fn section(&mut self, plane: [f32; 4], faces: &[[[f32; 3]; 3]], edges: &[[[f32; 3]; 2]]) {
        self.plane = plane;
        self.cut = None;
        if faces.is_empty() {
            return;
        }
        let points = faces.as_flattened();
        let outline = edges.as_flattened();
        let count = points.len() + outline.len();
        if count > u32::MAX as usize || count as u64 * 16 > self.device.limits().max_buffer_size {
            return;
        }
        let data: Vec<[f32; 4]> = points.iter().chain(outline).map(|&[x, y, z]| [x, y, z, 0.]).collect();
        let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Section cap"),
            contents: bytemuck::cast_slice(&data),
            usage: wgpu::BufferUsages::VERTEX,
        });
        if self.cut_lines.is_none() {
            self.cut_lines = Some(self.line_pipeline(Style::Outlines));
        }
        self.cut = Some((buffer, points.len() as u32, count as u32));
    }

    fn upload(&self, queue: &wgpu::Queue, matrix: &[[f32; 4]; 4], axes: [[f64; 3]; 3]) {
        queue.write_buffer(&self.matrix, 0, bytemuck::bytes_of(matrix));
        queue.write_buffer(&self.matrix, 64, bytemuck::bytes_of(&self.plane));
        queue.write_buffer(&self.matrix, 80, bytemuck::bytes_of(&self.material));
        let light = axes.map(|[x, y, z]| (-0.5 * x + 0.75 * y + z) as f32);
        queue.write_buffer(&self.matrix, 96, bytemuck::bytes_of(&light));
        let direction = axes.map(|v| v[2] as f32);
        if let Some(layer) = &self.translucent {
            layer.order(queue, &self.indices, self.opaque_end, direction);
        }
    }

    /// Submit at most once per view per frame.
    pub fn paint(&self, ui: &egui::Ui, rect: egui::Rect, camera: Camera) {
        let size = rect.size() * ui.ctx().pixels_per_point();
        if let Some(matrix) = camera.matrix([size.x.round() as u32, size.y.round() as u32]) {
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                Draw(self.clone(), matrix.map(|c| c.map(|v| v as f32)), camera.view_axes()),
            ));
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        if self.style != Style::Wireframe {
            pass.draw_indexed(0..self.opaque_end, 0, 0..1);
            if let Some((cut, faces, total)) = &self.cut {
                pass.set_vertex_buffer(0, cut.slice(..));
                pass.draw(0..*faces, 0..1);
                if let Some((pipeline, group)) = &self.cut_lines {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(*faces..*total, 0..1);
                }
                pass.set_vertex_buffer(0, self.vertices.slice(..));
            }
            if let Some(layer) = &self.translucent {
                pass.set_pipeline(&layer.pipeline);
                pass.set_bind_group(0, &layer.group, &[]);
                pass.draw_indexed(self.opaque_end..self.count, 0, 0..1);
            }
        }
        if let Some(lines) = &self.lines {
            pass.set_pipeline(&lines.pipeline);
            pass.set_bind_group(0, &lines.group, &[]);
            pass.set_index_buffer(lines.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..lines.count, 0, 0..1);
        }
        if let Some(marks) = &self.marks {
            marks.draw(pass);
        }
    }
}

struct Draw(MeshPass, [[f32; 4]; 4], [[f64; 3]; 3]);
impl CallbackTrait for Draw {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &egui_wgpu::ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        _: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        self.0.upload(queue, &self.1, self.2);
        vec![]
    }

    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _: &CallbackResources) {
        self.0.draw(pass);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
