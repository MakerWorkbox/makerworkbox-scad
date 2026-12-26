//! View-only clipping. Keep model coordinates for measurement and picking.
use super::*;
use scad_engine::Shape;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    pub axis: Axis,
    pub position: f64,
    pub flip: bool,
}

impl Default for Section {
    fn default() -> Self {
        Self { axis: Axis::Y, position: 0.5, flip: true }
    }
}

impl Section {
    fn at(self, bounds: Bounds) -> f64 {
        let axis = self.axis as usize;
        bounds.min[axis] + bounds.size()[axis] * self.position.clamp(0., 1.)
    }
}

pub(super) struct Cut {
    section: Section,
    at: f64,
    cap: Mesh,
}

impl Cut {
    fn new(section: Section, at: f64, mesh: &Mesh) -> (Self, Vec<[[f32; 3]; 2]>) {
        let axis = section.axis as usize;
        let x = (axis + 1) % 3;
        let y = (axis + 2) % 3;
        let world = |[u, v]: [f64; 2]| {
            let mut p = [at; 3];
            p[x] = u;
            p[y] = v;
            p
        };
        // Walking each triangle in winding order gives directed segments.
        // Interpolate from the kept end for identical shared-edge coordinates.
        let key = |p: [f64; 2]| p.map(|v| if v == 0. { 0 } else { v.to_bits() });
        let mut next = HashMap::<[u64; 2], Vec<[f64; 2]>>::new();
        let mut starts = Vec::new();
        for (i, ids) in mesh.triangles.iter().enumerate() {
            if !visible(mesh, i) {
                continue;
            }
            let vertices = ids.map(|id| mesh.vertices[id as usize]);
            let keep = vertices.map(|p| if section.flip { p[axis] >= at } else { p[axis] <= at });
            if keep[0] == keep[1] && keep[1] == keep[2] {
                continue;
            }
            let mut points = [[0.; 2]; 2];
            for a in 0..3 {
                let b = (a + 1) % 3;
                if keep[a] == keep[b] {
                    continue;
                }
                let (p, q) = if keep[a] { (vertices[a], vertices[b]) } else { (vertices[b], vertices[a]) };
                let t = (at - p[axis]) / (q[axis] - p[axis]);
                points[usize::from(keep[a])] = [x, y].map(|j| p[j] + (q[j] - p[j]) * t);
            }
            let [a, b] = points;
            if a != b {
                starts.push(a);
                next.entry(key(a)).or_default().push(b);
            }
        }
        let mut loops = Vec::new();
        for start in starts {
            let mut p = start;
            let mut path = Vec::new();
            while let Some(q) = next.get_mut(&key(p)).and_then(Vec::pop) {
                path.push(p);
                if q == start {
                    if path.len() >= 3 {
                        loops.push(path);
                    }
                    break;
                }
                p = q;
            }
        }
        let shape = Shape::from_nonzero(&loops);
        let mut cap = shape.to_mesh();
        for p in &mut cap.vertices {
            *p = world([p[0], p[1]]);
        }
        let mut edges = Vec::new();
        for path in &shape.outlines {
            for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
                edges.push([a, b].map(|p| world(p).map(|v| v as f32)));
            }
        }
        (Self { section, at, cap }, edges)
    }

    fn plane(&self) -> [f32; 4] {
        let mut plane = [0.; 4];
        let sign = if self.section.flip { 1. } else { -1. };
        plane[self.section.axis as usize] = sign;
        plane[3] = -sign * self.at as f32;
        plane
    }
    pub(super) fn pick(
        &self,
        camera: Camera,
        pixel: [f64; 2],
        size: [u32; 2],
        mesh: &Mesh,
        hide_cap: bool,
    ) -> Option<Hit> {
        let cap = triangles(&self.cap).take(if hide_cap { 0 } else { usize::MAX }).map(|mut t| {
            t.part = u64::MAX;
            t
        });
        camera.pick_where(pixel, size, triangles(mesh).chain(cap), |hit| {
            let value = hit.point[self.section.axis as usize];
            hit.part == u64::MAX || if self.section.flip { value >= self.at } else { value <= self.at }
        })
    }
}

impl SolidView {
    /// Set or clear a section and return the plane coordinate in millimeters.
    pub fn section(&mut self, section: Option<Section>) -> Option<f64> {
        let surface = self.surface.as_mut()?;
        if surface.cut.as_ref().map(|c| c.section) == section {
            return surface.cut.as_ref().map(|c| c.at);
        }
        self.start = None;
        self.end = None;
        let Some(section) = section else {
            surface.pass.section([0.; 4], &[], &[]);
            surface.cut = None;
            return None;
        };
        let Geometry::Solid(mesh) = surface.geometry.as_ref() else { return None };
        let at = section.at(surface.bounds);
        let (cut, edges) = Cut::new(section, at, mesh);
        let faces: Vec<_> =
            cut.cap.triangles.iter().map(|tri| tri.map(|i| cut.cap.vertices[i as usize].map(|v| v as f32))).collect();
        surface.pass.section(cut.plane(), &faces, &edges);
        surface.cut = Some(cut);
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn model(text: &str) -> Mesh {
        let mut files = scad_engine::MemoryFiles::default();
        files.insert("test.scad", text.as_bytes());
        let result = scad_engine::Engine::default().render(&scad_engine::Job {
            path: "test.scad",
            files: &files,
            overrides: &[],
            options: Default::default(),
            cancelled: &|| false,
        });
        let geometry = result.rendered.geometry.unwrap();
        let Geometry::Solid(mesh) = geometry.as_ref() else { panic!() };
        mesh.clone()
    }
    #[test]
    fn hollow_sections_keep_the_void_on_both_sides_of_every_axis() {
        let mesh = model("difference(){cube(10,center=true);cube(6,center=true);}");
        let bounds = mesh.bounds().unwrap();
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            for flip in [false, true] {
                let section = Section { axis, position: 0.5, flip };
                assert_eq!(section.at(bounds), 0.);
                let (cut, edges) = Cut::new(section, 0., &mesh);
                let i = axis as usize;
                let u = (i + 1) % 3;
                let v = (i + 2) % 3;
                assert!(edges.len() >= 8);
                let area: f64 = cut
                    .cap
                    .triangles
                    .iter()
                    .map(|tri| {
                        let [a, b, c] = tri.map(|j| cut.cap.vertices[j as usize]);
                        assert_eq!(a[i], 0.);
                        ((b[u] - a[u]) * (c[v] - a[v]) - (c[u] - a[u]) * (b[v] - a[v])).abs() / 2.
                    })
                    .sum();
                assert!((area - 64.).abs() < 1e-6, "{axis:?} {flip} area {area}");
                let mut section = section;
                section.position = 0.25;
                assert_eq!(section.at(bounds), -2.5);
            }
        }
    }

    #[test]
    fn measure_on_the_cap_and_ignore_removed_geometry() {
        let mesh = model("cube(10,center=true);");
        let size = [640, 480];
        let mut camera = Camera::fit([-5.; 3], [5.; 3], size).unwrap();
        camera.orbit([-25f64.to_radians(), -55f64.to_radians()]);
        let center = [320., 240.];
        let section = Section { axis: Axis::Z, position: 0.5, flip: false };
        let (cut, _) = Cut::new(section, 0., &mesh);
        for ortho in [false, true] {
            camera.set_orthographic(ortho);
            let cap = cut.pick(camera, center, size, &mesh, false).unwrap();
            assert!(cap.point[2].abs() < 1e-6);
            assert!(SurfaceHit::from_hit(&mesh, cap).is_none());
            let rear = cut.pick(camera, center, size, &mesh, true).unwrap();
            assert!((rear.point[2] + 5.).abs() < 1e-6);
            assert!((cap.distance_mm(rear) - 5.).abs() < 1e-6);
            let (other, _) = Cut::new(Section { flip: true, ..section }, 0., &mesh);
            let front = other.pick(camera, center, size, &mesh, false).unwrap();
            assert!((front.point[2] - 5.).abs() < 1e-6);
        }
    }
}
