//! Inspection overlays use the model vertex buffer and the section plane.
use super::*;

pub struct Mark {
    pub triangles: Vec<[u32; 3]>,
    pub color: [u8; 3],
    pub selected: bool,
}

#[derive(Clone)]
struct Pipeline(wgpu::RenderPipeline, wgpu::BindGroup);

impl Pipeline {
    fn new(mesh: &MeshPass, shader: &wgpu::ShaderModule, depth: wgpu::CompareFunction) -> Self {
        let pipeline = mesh.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Inspection overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0=>Float32x3],
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: 4,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1=>Unorm8x4],
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("mark"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: mesh.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(depth),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: -1, slope_scale: -1., clamp: 0. },
            }),
            primitive: Default::default(),
            multisample: wgpu::MultisampleState { count: mesh.samples, ..Default::default() },
            multiview_mask: None,
            cache: None,
        });
        let group = mesh.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: mesh.matrix.as_entire_binding() }],
        });
        Self(pipeline, group)
    }
}

#[derive(Clone)]
pub(super) struct Overlay {
    pipelines: [Pipeline; 2],
    indices: wgpu::Buffer,
    colors: wgpu::Buffer,
    ranges: Arc<Vec<(std::ops::Range<u32>, usize)>>,
}
impl Overlay {
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.set_vertex_buffer(1, self.colors.slice(..));
        for (i, (range, layer)) in self.ranges.iter().enumerate() {
            let Pipeline(p, g) = &self.pipelines[*layer];
            pass.set_pipeline(p);
            pass.set_bind_group(0, g, &[]);
            pass.draw_indexed(range.clone(), 0, i as u32..i as u32 + 1);
        }
    }
}

impl MeshPass {
    pub fn set_marks(&mut self, marks: impl IntoIterator<Item = Mark>) -> Result<(), &'static str> {
        let mut marks: Vec<_> = marks.into_iter().collect();
        // A triangle can belong to multiple findings. Draw the user's choice last.
        marks.sort_by_key(|m| m.selected);
        let mut ranges = Vec::new();
        let mut colors = Vec::new();
        let mut indices = Vec::new();
        for mark in marks {
            if mark.triangles.is_empty() {
                continue;
            }
            let start = indices.len() as u32;
            let corners = mark.triangles.as_flattened();
            let count = indices.len() + corners.len();
            if count > u32::MAX as usize || count as u64 * 4 > self.device.limits().max_buffer_size {
                return Err("Too many inspection triangles.");
            }
            if corners.iter().any(|&i| u64::from(i) >= self.vertices.size() / 16) {
                return Err("Invalid inspection triangle.");
            }
            indices.extend_from_slice(corners);
            let range = start..count as u32;
            let [r, g, b] = mark.color;
            colors.push([r, g, b, if mark.selected { 204u8 } else { 128u8 }]);
            ranges.push((range.clone(), 0));
            if mark.selected {
                colors.push([r, g, b, 77]);
                ranges.push((range, 1));
            }
        }
        if ranges.is_empty() {
            self.marks = None;
            return Ok(());
        }
        let pipelines = self.marks.take().map(|o| o.pipelines).unwrap_or_else(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Inspection marks"),
                source: shader_source(self.format),
            });
            [wgpu::CompareFunction::LessEqual, wgpu::CompareFunction::Always]
                .map(|depth| Pipeline::new(self, &shader, depth))
        });
        let upload = |contents: &[u8], usage| {
            self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage })
        };
        self.marks = Some(Overlay {
            pipelines,
            indices: upload(bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
            colors: upload(bytemuck::cast_slice(&colors), wgpu::BufferUsages::VERTEX),
            ranges: Arc::new(ranges),
        });
        Ok(())
    }
}
