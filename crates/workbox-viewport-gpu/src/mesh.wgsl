fn target_color(rgb: vec3<f32>, alpha: f32) -> vec4<f32> {
    if (SRGB_TARGET) {
        let linear = select(pow((rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), rgb / 12.92, rgb <= vec3<f32>(0.04045));
        return vec4<f32>(linear, alpha);
    }
    return vec4<f32>(rgb, alpha);
}

struct View {
    camera: mat4x4<f32>,
    plane: vec4<f32>,
    material: vec4<f32>,
    light: vec3<f32>,
}
@group(0) @binding(0) var<uniform> view: View;

fn clipped(world: vec3<f32>) -> bool {
    return dot(view.plane, vec4<f32>(world, 1.0)) < 0.0;
}

struct Surface {
    @builtin(position) position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) @interpolate(flat) color: vec4<f32>,
}

@vertex
fn vertex(@location(0) point: vec3<f32>, @location(1) rgba: vec4<f32>) -> Surface {
    return Surface(view.camera * vec4<f32>(point, 1.0), point, select(rgba, view.material, rgba.a == 0.0 && rgba.r > 0.0));
}

@fragment
fn shade(surface: Surface) -> @location(0) vec4<f32> {
    let normal = normalize(cross(dpdx(surface.world), dpdy(surface.world)));
    // Transparent faces never enter the index buffer. The extra, unindexed
    // section vertices use zero alpha to distinguish the hatched cut.
    if (surface.color.a == 0.0) {
        let stripe = fract((surface.position.x + surface.position.y) / 9.0);
        let fill = mix(vec3<f32>(0.49, 0.31, 0.12), vec3<f32>(0.98, 0.78, 0.41), smoothstep(0.07, 0.20, stripe));
        return target_color(fill, 1.0);
    }
    if (clipped(surface.world)) { discard; }
    // Camera-relative key light and ambient fill keep opposite views legible.
    let light = 0.62 + 0.42 * abs(dot(normal, normalize(view.light)));
    return target_color(surface.color.rgb * light, surface.color.a);
}


// Offset strokes by a bounded fraction of clip depth. Polygon slope bias
// can push nearly edge-on faces behind the next wall of a thin shell.
@vertex
fn edge_vertex(@location(0) point: vec3<f32>, @location(1) rgba: vec4<f32>) -> Surface {
    var clip = view.camera * vec4<f32>(point, 1.0);
    clip.z -= clip.w * 0.00035;
    return Surface(clip, point, rgba);
}

@fragment
fn outline(surface: Surface) -> @location(0) vec4<f32> {
    if (surface.color.a != 0.0 && clipped(surface.world)) { discard; }
    return target_color(vec3<f32>(0.0784, 0.0941, 0.1137), 0.55);
}

@fragment
fn wire(surface: Surface) -> @location(0) vec4<f32> {
    if (surface.color.a != 0.0 && clipped(surface.world)) { discard; }
    return target_color(vec3<f32>(0.19, 0.63, 0.65), 1.0);
}


@fragment
fn mark(surface: Surface) -> @location(0) vec4<f32> {
    if (clipped(surface.world)) { discard; }
    return target_color(surface.color.rgb, surface.color.a);
}
