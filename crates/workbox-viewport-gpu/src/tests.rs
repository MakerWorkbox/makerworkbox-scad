use super::*;
use std::time::Duration;

#[test]
#[ignore = "requires a graphics adapter"]
fn depth_resolves_overlapping_faces_in_both_orders() {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let vertices = [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.], [-1., -1., -1.], [1., -1., -0.2], [0., 1., -0.6]];
    for invalid in [&[][..], &[0, 1], &[0, 1, 6]] {
        assert!(MeshPass::new(&device, format, &vertices, invalid).is_err());
    }
    let inspect = |mark: Option<Mark>,
                   format,
                   indices: &[u32],
                   style: Style,
                   colors: &[[u8; 4]],
                   clip: bool,
                   cap: bool|
     -> [u8; 4] {
        let mut mesh = MeshPass::colored(&device, format, &vertices, indices, colors).unwrap();
        mesh.set_material([0, 0, 255]);
        if let Some(mark) = mark {
            let mut layers = vec![mark];
            if layers[0].selected {
                layers.push(Mark { triangles: layers[0].triangles.clone(), color: [255, 0, 0], selected: false });
            }
            mesh.set_marks(layers).unwrap();
            assert!(
                mesh.set_marks([Mark { triangles: vec![[0, 1, u32::MAX]], color: [0; 3], selected: false }]).is_err()
            );
        }
        if clip {
            let fill = [[[-1., -1., -0.1], [1., -1., -0.1], [0., 1., -0.1]]];
            mesh.section([0., 0., -1., -0.1], if cap { &fill } else { &[] }, &[[fill[0][0], fill[0][1]]]);
        }
        if style != Style::Shaded {
            mesh.set_style(style, &[[0, 1], [1, 2], [2, 0]]);
        }
        let mut camera = Camera::fit([-1., -1., -1.], [1., 1., 0.], [64, 64]).unwrap();
        camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
        let matrix = camera.matrix([64, 64]).unwrap().map(|c| c.map(|v| v as f32));
        mesh.upload(&queue, &matrix, camera.view_axes());
        let size = wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 };
        let texture = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let target = texture(format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let depth = texture(wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target.create_view(&Default::default()),
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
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
            mesh.draw(&mut pass);
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            size: 64 * 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            label: None,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout { bytes_per_row: Some(256), ..Default::default() },
            },
            size,
        );
        let index = queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device
            .poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: Some(Duration::from_secs(10)) })
            .unwrap();
        let pixels = buffer.slice(..).get_mapped_range().unwrap();
        assert_eq!(&pixels[..4], &[0; 4]);
        let center = 32 * 256 + 32 * 4;
        if clip && !cap && indices.len() == 3 {
            assert!(pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 0), "{style:?} leaked removed geometry");
        } else if style == Style::Wireframe {
            assert_eq!(pixels[center + 3], 0);
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        } else if colors.is_empty() {
            assert_eq!(pixels[center + 3], 255);
            assert!(pixels[center + 2] > pixels[center]);
        }
        pixels[center..center + 4].try_into().unwrap()
    };
    let draw = |format, indices: &[u32], style, colors: &[[u8; 4]], clip, cap| {
        inspect(None, format, indices, style, colors, clip, cap)
    };
    let render = |indices: &[u32], style: Style, colors: &[[u8; 4]]| draw(format, indices, style, colors, false, false);
    let inherited = render(&[0, 1, 2], Style::Shaded, &[]);
    assert_eq!(inherited[0], 0);
    assert!(inherited[2] > 150);
    let gray = [[128, 128, 128, 255]];
    let srgb = draw(wgpu::TextureFormat::Rgba8UnormSrgb, &[0, 1, 2], Style::Shaded, &gray, false, false);
    let linear = render(&[0, 1, 2], Style::Shaded, &gray);
    assert!(srgb[0].abs_diff(linear[0]) <= 1, "{srgb:?} vs {linear:?}");
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let glass = [255, 0, 0, 128];
    let hidden = [0; 4];
    let faces = [0, 1, 2, 3, 4, 5];
    for style in [Style::Wireframe, Style::Outlines] {
        draw(format, &faces[..3], style, &[red], true, false);
    }
    let cut = draw(format, &faces, Style::Shaded, &[red, blue], true, false);
    assert!(cut[2] > 0 && cut[0] == 0, "{cut:?}");
    let fill = draw(format, &faces, Style::Outlines, &[red, blue], true, true);
    assert!(fill[0] > fill[2] && fill[1] > 0, "{fill:?}");
    let rear = [0, 0, 255, 128];
    let layers = render(&faces, Style::Shaded, &[glass, rear]);
    assert_eq!(layers, render(&[3, 4, 5, 0, 1, 2], Style::Shaded, &[rear, glass]));
    assert!(layers[0] > layers[2]);
    let front_red = render(&faces, Style::Shaded, &[red, blue]);
    assert!(front_red[0] > 180 && front_red[2] == 0);
    let overlay = |ids, selected, clip| {
        inspect(
            Some(Mark { triangles: vec![ids], color: [0, 255, 0], selected }),
            format,
            &faces,
            Style::Shaded,
            &[red, blue],
            clip,
            false,
        )
    };
    assert_eq!(overlay([3, 4, 5], false, false), front_red);
    assert!((74..80).contains(&overlay([3, 4, 5], true, false)[1]));
    assert!((125..131).contains(&overlay([0, 1, 2], false, false)[1]));
    assert!(overlay([0, 1, 2], true, false)[1] > 210);
    assert_eq!(overlay([0, 1, 2], true, true), cut);
    let mixed = render(&faces, Style::Shaded, &[glass, blue]);
    assert!(mixed[0] > 90 && mixed[2] > 60 && mixed[3] == 255, "{mixed:?}");
    assert_eq!(mixed, render(&[3, 4, 5, 0, 1, 2], Style::Shaded, &[blue, glass]));
    assert_eq!(render(&faces, Style::Shaded, &[hidden, hidden]), [0; 4]);
    let center = |indices: &[u32]| render(indices, Style::Shaded, &[]);
    render(&[0, 1, 2], Style::Wireframe, &[]);
    render(&[0, 1, 2], Style::Outlines, &[]);
    let front = center(&[0, 1, 2]);
    assert_ne!(front, center(&[3, 4, 5]));
    assert_eq!(front, center(&[0, 1, 2, 3, 4, 5]));
    assert_eq!(front, center(&[3, 4, 5, 0, 1, 2]));
}

#[test]
fn material_seams_split_only_shared_corners() {
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let vertices = [[0.; 3]; 4];
    let faces = [0, 1, 2, 2, 3, 0];
    assert!(pack(&vertices, &faces, &[red]).is_err());
    assert_eq!(pack(&vertices, &faces, &[red, red]).unwrap().vertices.len(), 4);
    let data = pack(&vertices, &faces, &[red, blue]).unwrap();
    assert_eq!(data.vertices.len(), 6);
    for (index, &id) in data.indices.iter().enumerate() {
        assert_eq!(data.vertices[id as usize][3].to_ne_bytes(), if index < 3 { red } else { blue });
    }
}
