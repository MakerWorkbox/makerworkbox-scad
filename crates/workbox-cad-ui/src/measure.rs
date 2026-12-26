//! Model-space measurements. A feature retains the clicked point for angle and offset measurements.
use super::*;
use glam::DVec3 as V;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Point,
    Corner,
    Line(V, V),
    Plane(V, f64),
    Circle(V, f64),
    Cylinder(V, V, f64),
    Sphere(V, f64),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pick {
    at: V,
    kind: Kind,
}

#[derive(Default)]
pub(super) struct Reading {
    pub point: Option<V>,
    pub between: Option<[V; 2]>,
    pub angle: Option<f64>,
    pub diameter: Option<f64>,
    pub text: String,
}

impl Pick {
    pub fn point(hit: Hit) -> Self {
        Self { at: hit.point.into(), kind: Kind::Point }
    }
    fn center(self) -> V {
        match self.kind {
            Kind::Sphere(c, _) | Kind::Circle(c, _) => c,
            _ => self.at,
        }
    }
    fn segment(self) -> Option<[V; 2]> {
        match self.kind {
            Kind::Line(a, b) | Kind::Cylinder(a, b, _) => Some([a, b]),
            _ => None,
        }
    }
    fn normal(self) -> Option<V> {
        if let Kind::Plane(n, _) = self.kind { Some(n) } else { None }
    }
    fn closest(self, p: V) -> V {
        if let Some([a, b]) = self.segment() {
            on_line(p, a, b)
        } else if let Some(n) = self.normal() {
            p + n * (self.at - p).dot(n)
        } else {
            self.center()
        }
    }
    fn single(self) -> Reading {
        let mut r = Reading { point: Some(self.center()), between: self.segment(), ..Default::default() };
        r.text = match self.kind {
            Kind::Point => "Position".into(),
            Kind::Corner => "Position of the corner".into(),
            Kind::Plane(_, area) => format!("Flat face of {area:.1} mm²"),
            Kind::Line(..) => "Length of the edge".into(),
            Kind::Circle(_, d) => {
                r.diameter = Some(d);
                "Circle and its center".into()
            }
            Kind::Sphere(_, d) => {
                r.diameter = Some(d);
                "Sphere and its center".into()
            }
            Kind::Cylinder(_, _, d) => {
                r.diameter = Some(d);
                "Cylinder and its axis".into()
            }
        };
        if r.between.is_some() {
            r.point = None;
        }
        r
    }
    pub fn reading(self, other: Option<Self>) -> Reading {
        let Some(b) = other else { return self.single() };
        let (points, angle, clicked) = relate(self, b);
        Reading {
            between: Some(points),
            angle,
            text: if clicked { "Between the clicked points" } else { "Distance between features" }.into(),
            ..Default::default()
        }
    }
}

fn on_line(p: V, a: V, b: V) -> V {
    let d = b - a;
    a + d * ((p - a).dot(d) / d.length_squared().max(f64::MIN_POSITIVE)).clamp(0., 1.)
}

fn relate(a: Pick, b: Pick) -> ([V; 2], Option<f64>, bool) {
    let degrees = |x: f64| x.abs().min(1.).acos().to_degrees();
    if a.normal().is_none() && a.segment().is_none() {
        return ([a.center(), b.closest(a.center())], None, false);
    }
    if b.normal().is_none() && (b.segment().is_none() || a.normal().is_some()) {
        let ([to, from], angle, clicked) = relate(b, a);
        return ([from, to], angle, clicked);
    }
    if let Some([p, q]) = a.segment() {
        let u = q - p;
        let from = a.closest(a.at);
        if let Some([r, s]) = b.segment() {
            let v = s - r;
            let cosine = u.normalize().dot(v.normalize());
            if 1. - cosine.abs() > 1e-8 {
                let (uu, vv, uv) = (u.length_squared(), v.length_squared(), u.dot(v));
                let t = (uv * v.dot(p - r) - vv * u.dot(p - r)) / (uu * vv - uv * uv);
                let end = b.closest(p + u * t.clamp(0., 1.));
                return ([a.closest(end), end], Some(degrees(cosine)), false);
            }
            let end = b.closest(from);
            return ([a.closest(end), end], None, false);
        }
        let sine = u.normalize().dot(b.normal().unwrap());
        if sine.abs() > 1e-4 {
            return ([a.at, b.at], Some(90. - degrees(sine)), true);
        }
        return ([from, b.closest(from)], None, false);
    }
    let (u, v) = (a.normal().unwrap(), b.normal().unwrap());
    if u.cross(v).length() > 1e-4 {
        return ([a.at, b.at], Some(degrees(u.dot(v))), true);
    }
    ([a.at, b.closest(a.at)], None, false)
}

pub(super) fn circle(points: &[V]) -> Option<(V, f64, V)> {
    let origin = *points.first()?;
    let u = points.iter().map(|p| *p - origin).max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
    let v = points
        .iter()
        .map(|p| *p - origin)
        .max_by(|a, b| u.cross(*a).length_squared().total_cmp(&u.cross(*b).length_squared()))?;
    let n = u.cross(v);
    if points.len() < 5 || n.length_squared() <= 1e-12 * u.length_squared() * v.length_squared() {
        return None;
    }
    let c = origin + (n.cross(u) * v.length_squared() + v.cross(n) * u.length_squared()) / (2. * n.length_squared());
    Some((c, origin.distance(c), n.normalize()))
}

fn round(points: &[V], normals: &[V], tol: f64) -> Option<Kind> {
    let n = normals[0];
    let axis = normals
        .iter()
        .map(|other| n.cross(*other))
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?
        .try_normalize()?;
    if normals.iter().all(|face| axis.dot(*face).abs() < 1e-5) {
        let flat: Vec<_> = points.iter().map(|p| *p - axis * p.dot(axis)).collect();
        // Opposite ends of one cylinder generator project to the same sample.
        let mut distinct = Vec::new();
        for &p in &flat {
            if distinct.iter().all(|q| p.distance(*q) > tol) {
                distinct.push(p);
            }
            if distinct.len() == 5 {
                break;
            }
        }
        if distinct.len() < 5 {
            return None;
        }
        let (center, radius, _) = circle(&flat)?;
        if radius > tol && flat.iter().all(|p| (p.distance(center) - radius).abs() < tol) {
            let (min, max) = points
                .iter()
                .map(|p| axis.dot(*p))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            if max - min > tol {
                return Some(Kind::Cylinder(center + axis * min, center + axis * max, 2. * radius));
            }
        }
        return None;
    }
    let (c, r, normal) = circle(points)?;
    let v = points.iter().map(|p| *p - c).max_by(|a, b| normal.dot(*a).abs().total_cmp(&normal.dot(*b).abs()))?;
    if normal.dot(v).abs() < tol || points.len() < 10 {
        return None;
    }
    let center = c + normal * ((v.length_squared() - r * r) / (2. * normal.dot(v)));
    let radius = center.distance(points[0]);
    points.iter().all(|p| (p.distance(center) - radius).abs() < tol).then_some(Kind::Sphere(center, 2. * radius))
}

fn sides([a, b, c]: [u32; 3]) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [c, a]]
}
pub(super) struct Topology(Vec<[usize; 3]>);
impl Topology {
    pub(super) fn flat_bounds(&self, mesh: &Mesh, hit: Hit) -> Option<([f64; 3], [f64; 3])> {
        let Kind::Plane(normal, _) = feature(mesh, self, hit, -1.).kind else { return None };
        let mut stack = vec![hit.part as usize];
        let mut seen = HashSet::new();
        let mut min = V::from(hit.point);
        let mut max = min;
        while let Some(i) = stack.pop() {
            if i == usize::MAX || !seen.insert(i) || normal.dot(V::from(face_normal(mesh, i))) < 1. - 1e-9 {
                continue;
            }
            for p in mesh.corners(mesh.triangles[i]) {
                min = min.min(p.into());
                max = max.max(p.into());
            }
            stack.extend(self.0[i]);
        }
        Some((min.to_array(), max.to_array()))
    }
    pub fn new(mesh: &Mesh) -> Self {
        let mut adjacent = vec![[usize::MAX; 3]; mesh.triangles.len()];
        let mut seen = HashMap::<[u32; 2], (usize, usize)>::new();
        for (i, &tri) in mesh.triangles.iter().enumerate() {
            if !visible(mesh, i) {
                continue;
            }
            for (j, [a, b]) in sides(tri).into_iter().enumerate() {
                let key = [a.min(b), a.max(b)];
                if let Some((k, l)) = seen.remove(&key) {
                    adjacent[i][j] = k;
                    adjacent[k][l] = i;
                } else {
                    seen.insert(key, (i, j));
                }
            }
        }

        Self(adjacent)
    }
}

/// Flood across gently turning triangles, keeping the boundary for edge snapping.
pub(super) fn feature(mesh: &Mesh, topology: &Topology, hit: Hit, reach: f64) -> Pick {
    classify(mesh, &topology.0, hit, reach, false)
}
fn classify(mesh: &Mesh, adjacent: &[[usize; 3]], hit: Hit, reach: f64, planar: bool) -> Pick {
    let Ok(seed) = usize::try_from(hit.part) else { return Pick::point(hit) };
    if seed >= mesh.triangles.len() {
        return Pick::point(hit);
    }
    let at = V::from(hit.point);
    let vertex = |i: u32| V::from(mesh.vertices[i as usize]);
    let mut todo = vec![seed];
    let mut visited = HashSet::new();
    let mut vertices = HashSet::new();
    let mut normals = Vec::new();
    let mut boundary = Vec::new();
    let mut area = 0.;
    let smooth = 35_f64.to_radians().cos();
    let threshold = if planar { 1. - 1e-9 } else { smooth };
    while let Some(i) = todo.pop() {
        if !visited.insert(i) {
            continue;
        }
        let ids = mesh.triangles[i];
        let [a, b, c] = ids.map(vertex);
        let n = V::from(face_normal(mesh, i));
        area += (b - a).cross(c - a).length() / 2.;
        normals.push(n);
        vertices.extend(ids);
        for (side, other) in sides(ids).into_iter().zip(adjacent[i]) {
            if other != usize::MAX && n.dot(V::from(face_normal(mesh, other))) > threshold {
                todo.push(other);
            } else {
                boundary.push(side);
            }
        }
    }
    let points: Vec<_> = vertices.into_iter().map(vertex).collect();
    let tol = points.iter().map(|p| p.distance(at)).fold(1., f64::max) * 1e-6;
    let edge = boundary.iter().copied().min_by(|a, b| {
        let dist = |[i, j]: [u32; 2]| on_line(at, vertex(i), vertex(j)).distance_squared(at);
        dist(*a).total_cmp(&dist(*b))
    });
    if let Some([a, b]) = edge
        && let snapped = on_line(at, vertex(a), vertex(b))
        && snapped.distance(at) <= reach
    {
        let mut chain = vec![a, b];
        let mut used = HashSet::from([a, b]);
        for _ in 0..2 {
            while chain.len() < 4000 {
                let end = chain[chain.len() - 1];
                let dir = (vertex(end) - vertex(chain[chain.len() - 2])).normalize();
                let Some(next) = boundary.iter().find_map(|&[i, j]| {
                    let next = if i == end {
                        j
                    } else if j == end {
                        i
                    } else {
                        return None;
                    };
                    (!used.contains(&next) && (vertex(next) - vertex(end)).normalize().dot(dir) > smooth)
                        .then_some(next)
                }) else {
                    break;
                };
                used.insert(next);
                chain.push(next);
            }
            chain.reverse();
        }
        let curve: Vec<_> = chain.iter().copied().map(vertex).collect();
        if let Some((c, r, n)) = circle(&curve)
            && curve.iter().all(|p| (*p - c).dot(n).abs() < tol && (p.distance(c) - r).abs() < tol)
        {
            return Pick { at: snapped, kind: Kind::Circle(c, 2. * r) };
        }
        let (p, q) = (curve[0], *curve.last().unwrap());
        if curve.iter().all(|v| v.distance(on_line(*v, p, q)) < tol) {
            for corner in [p, q] {
                if at.distance(corner) <= reach {
                    return Pick { at: corner, kind: Kind::Corner };
                }
            }
            return Pick { at: snapped, kind: Kind::Line(p, q) };
        }
        return Pick { at: snapped, kind: Kind::Point };
    }
    let normal = normals[0];
    let kind = if planar && visited.len() == 1 {
        Kind::Point
    } else if normals.iter().all(|n| n.dot(normal) > 1. - 1e-9) {
        Kind::Plane(normal, area)
    } else {
        if !planar && let Some(kind) = round(&points, &normals, tol) {
            kind
        } else if !planar {
            return classify(mesh, adjacent, hit, reach, true);
        } else {
            Kind::Point
        }
    };
    Pick { kind, at }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn render(text: &str) -> Mesh {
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
        let Geometry::Solid(m) = geometry.as_ref() else { panic!() };
        m.clone()
    }
    fn pick(mesh: &Mesh, n: V, at: V) -> Pick {
        let part = (0..mesh.triangles.len())
            .max_by(|&a, &b| n.dot(face_normal(mesh, a).into()).total_cmp(&n.dot(face_normal(mesh, b).into())))
            .unwrap();
        feature(mesh, &Topology::new(mesh), Hit { part: part as u64, point: at.into() }, 0.1)
    }
    #[test]
    fn box_face_corner_edge_and_perpendicular_distance() {
        let mesh = render("cube([10,20,30]);");
        let top = pick(&mesh, V::Z, V::new(4., 4., 30.));
        assert!(matches!(top.kind, Kind::Plane(_, 200.)));
        let base = pick(&mesh, -V::Z, V::new(6., 6., 0.));
        let [a, b] = top.reading(Some(base)).between.unwrap();
        assert_eq!(a.distance(b), 30.);
        assert_eq!(top.reading(Some(pick(&mesh, V::X, V::new(10., 6., 6.)))).angle, Some(90.));
        assert_eq!(pick(&mesh, V::Z, V::new(0., 0., 30.)).kind, Kind::Corner);
        let [a, b] = pick(&mesh, V::Z, V::new(5., 0., 30.)).single().between.unwrap();
        assert_eq!(a.distance(b), 10.);
        assert_eq!(readout::summary(&Geometry::Solid(mesh)), "6.00 cm³, 12 triangles");
    }
    #[test]
    fn round_features_report_diameter() {
        let mesh = render("cylinder(d=12,h=25,$fn=48);");
        for p in [
            pick(&mesh, V::X, V::new(6., 0., 10.)),
            pick(&mesh, V::Z, V::new(6., 0., 25.)),
            pick(&render("sphere(r=6,$fn=48);"), V::Z, V::new(0., 0., 6.)),
        ] {
            assert!(p.single().diameter.is_some_and(|d| (d - 12.).abs() < 1e-5), "{p:?}");
        }
    }

    #[test]
    fn folded_panels_are_not_a_cylinder() {
        let points = [V::ZERO, V::X, V::new(2., 0.2, 0.)];
        let vertices: Vec<_> = points.into_iter().chain(points.map(|p| p + V::Z)).collect();
        assert!(round(&vertices, &[V::Y, V::new(-0.2, 1., 0.).normalize()], 1e-6).is_none());
    }

    #[test]
    fn angle_uses_clicked_points_on_the_cylinder_wall() {
        let wall = Pick { at: V::X * 5., kind: Kind::Cylinder(V::ZERO, V::Z * 10., 10.) };
        let face = Pick { at: wall.at + V::Z * 10., kind: Kind::Plane(V::Z, 100.) };
        let ([a, b], angle, clicked) = relate(wall, face);
        assert_eq!((clicked, angle, a.distance(b)), (true, Some(90.), 10.));
    }
}
