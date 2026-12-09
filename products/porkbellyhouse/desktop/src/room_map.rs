use crate::{RoomBounds, RoomDrawing, RoomGeometry, RoomPin, SpatialMapPoint, Workbench};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::fmt::Write;
use std::rc::Rc;

// World space is in metres, with Y up. Fit on entry or an explicit reset;
// ordinary telemetry frames only move markers inside the current camera.
fn fit(points: ModelRc<SpatialMapPoint>, floor: f32) -> RoomBounds {
    let mut lo = [f32::INFINITY, floor, f32::INFINITY];
    let mut hi = [f32::NEG_INFINITY, floor, f32::NEG_INFINITY];
    for p in points.iter() {
        for (i, v) in [p.x, p.y, p.z].into_iter().enumerate() {
            lo[i] = lo[i].min(v);
            hi[i] = hi[i].max(v);
        }
    }
    if points.row_count() == 0 {
        lo = [-1., floor, -1.];
        hi = [1., floor + 1.5, 1.];
    }
    let half = |i: usize| (hi[i] - lo[i]) * 0.5;
    let centre = |i: usize| lo[i] + half(i);
    let radius = half(0).hypot(half(2)).hypot(half(1)).max(1.0);
    // Keep grid measurements readable across desktop- and room-scale tracking.
    let wanted = (half(0).max(half(2)).max(0.7) / 4.).max(0.125);
    let grid = 2_f32.powf(wanted.log2().ceil());
    RoomBounds {
        cx: centre(0),
        cy: centre(1),
        cz: centre(2),
        radius,
        grid,
    }
}

struct Camera {
    frame: RoomBounds,
    yaw: (f32, f32),
    pitch: (f32, f32),
    scale: f32,
    centre: (f32, f32),
}
impl Camera {
    fn at(&self, x: f32, y: f32, z: f32) -> (f32, f32, f32) {
        let (x, y, z) = (x - self.frame.cx, y - self.frame.cy, z - self.frame.cz);
        let (sy, cy) = self.yaw;
        let (sp, cp) = self.pitch;
        let forward = x * sy + z * cy;
        (
            self.centre.0 + self.scale * (x * cy - z * sy),
            self.centre.1 + self.scale * (forward * sp - y * cp),
            forward * cp + y * sp,
        )
    }
    fn line(&self, path: &mut String, from: [f32; 3], to: [f32; 3]) {
        let (x, y, _) = self.at(from[0], from[1], from[2]);
        let (u, v, _) = self.at(to[0], to[1], to[2]);
        write!(path, "M{x:.2} {y:.2}L{u:.2} {v:.2}").unwrap();
    }
}

// The driver reports a w,x,y,z quaternion. Show a short -Z viewing frustum
// for a station and a bevelled puck for a tracked device, both in local axes.
fn marker_shape(camera: &Camera, p: &SpatialMapPoint) -> String {
    let norm = (p.qw * p.qw + p.qx * p.qx + p.qy * p.qy + p.qz * p.qz).sqrt();
    if !norm.is_finite() || norm < 0.001 {
        return String::new();
    }
    let [w, x, y, z] = [p.qw, p.qx, p.qy, p.qz].map(|n| n / norm);
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let (cx, cy, _) = camera.at(p.x, p.y, p.z);
    let size = (camera.scale * 0.28).clamp(13., 24.) / camera.scale;
    let project_local = |v: [f32; 3]| {
        let t = cross([x, y, z], v).map(|a| 2. * a);
        let u = cross([x, y, z], t);
        let v = std::array::from_fn::<_, 3, _>(|i| (v[i] + w * t[i] + u[i]) * size);
        let (sx, sy, _) = camera.at(p.x + v[0], p.y + v[1], p.z + v[2]);
        (32. + sx - cx, 32. + sy - cy)
    };
    let mut path = String::new();
    let mut edge = |a, b| {
        let (x, y) = project_local(a);
        let (u, v) = project_local(b);
        write!(path, "M{x:.2} {y:.2}L{u:.2} {v:.2}").unwrap();
    };
    if p.base {
        let corners = [
            [-0.45, -0.45, -1.],
            [0.45, -0.45, -1.],
            [0.45, 0.45, -1.],
            [-0.45, 0.45, -1.],
        ];
        for i in 0..4 {
            edge([0.; 3], corners[i]);
            edge(corners[i], corners[(i + 1) % 4]);
        }
    } else {
        let vertex = |i: usize, y: f32| {
            let a = i as f32 * std::f32::consts::TAU / 6.;
            [0.65 * a.cos(), y, 0.8 * a.sin()]
        };
        for i in 0..6 {
            for y in [-0.2, 0.2] {
                edge(vertex(i, y), vertex(i + 1, y));
            }
            edge(vertex(i, -0.2), vertex(i, 0.2));
        }
        edge([-0.16, 0.21, 0.12], [0., 0.21, -0.28]);
        edge([0., 0.21, -0.28], [0.16, 0.21, 0.12]);
    }
    path
}

fn project(
    points: ModelRc<SpatialMapPoint>,
    frame: RoomBounds,
    floor: f32,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    width: f32,
    height: f32,
) -> RoomDrawing {
    if width <= 0. || height <= 0. || frame.grid <= 0. {
        return RoomDrawing::default();
    }
    let grid = frame.grid;
    let gx = (frame.cx / grid).round() * grid;
    let gz = (frame.cz / grid).round() * grid;
    let half = grid * 5.;
    let cam = Camera {
        scale: (width - 72.).min(height - 56.).max(1.) * 0.5 * zoom / frame.radius.max(0.1),
        centre: (width * 0.5, height * 0.49),
        frame,
        yaw: yaw.to_radians().sin_cos(),
        pitch: pitch.to_radians().sin_cos(),
    };
    let mut lines = String::new();
    let mut axes = String::new();
    for i in -5..=5 {
        let x = gx + i as f32 * grid;
        let z = gz + i as f32 * grid;
        cam.line(
            if x.abs() < grid * 0.01 {
                &mut axes
            } else {
                &mut lines
            },
            [x, floor, gz - half],
            [x, floor, gz + half],
        );
        cam.line(
            if z.abs() < grid * 0.01 {
                &mut axes
            } else {
                &mut lines
            },
            [gx - half, floor, z],
            [gx + half, floor, z],
        );
    }
    let mut ground = String::new();
    for (op, x, z) in [
        ('M', -half, -half),
        ('L', half, -half),
        ('L', half, half),
        ('L', -half, half),
    ] {
        let (u, v, _) = cam.at(gx + x, floor, gz + z);
        write!(ground, "{op}{u:.2} {v:.2}").unwrap();
    }
    ground.push('Z');
    let mut pins: Vec<_> = points
        .iter()
        .map(|point| {
            let (x, y, depth) = cam.at(point.x, point.y, point.z);
            let (_, foot_y, _) = cam.at(point.x, floor, point.z);
            (
                depth,
                RoomPin {
                    direction: marker_shape(&cam, &point).into(),
                    point,
                    x,
                    y,
                    foot_y,
                },
            )
        })
        .collect();
    pins.sort_by(|a, b| a.0.total_cmp(&b.0));
    RoomDrawing {
        grid_lines: lines.into(),
        axes: axes.into(),
        ground: ground.into(),
        pins: Rc::new(VecModel::from(
            pins.into_iter().map(|(_, p)| p).collect::<Vec<_>>(),
        ))
        .into(),
    }
}

pub fn wire(ui: &Workbench) {
    let geometry = ui.global::<RoomGeometry>();
    geometry.on_fit(fit);
    geometry.on_project(project);
    geometry.on_nearest(|pins, x, y| {
        // At overlaps the front-most, last painted marker gets the click.
        (0..pins.row_count())
            .rev()
            .filter_map(|i| pins.row_data(i))
            .find(|p| (p.x - x).hypot(p.y - y) <= 15.)
            .map(|p| p.point.serial)
            .unwrap_or_default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orbit_preserves_height_and_changes_depth_order_in_world_space() {
        let points: ModelRc<_> = Rc::new(VecModel::from(vec![
            SpatialMapPoint {
                y: 0.,
                z: -1.,
                serial: "far".into(),
                ..Default::default()
            },
            SpatialMapPoint {
                y: 1.75,
                z: -1.,
                serial: "raised".into(),
                ..Default::default()
            },
            SpatialMapPoint {
                y: 0.,
                z: 1.,
                serial: "near".into(),
                ..Default::default()
            },
        ]))
        .into();
        let bounds = fit(points.clone(), 0.);
        let render = |yaw, pitch, zoom| {
            project(
                points.clone(),
                bounds.clone(),
                0.,
                yaw,
                pitch,
                zoom,
                640.,
                360.,
            )
        };
        let side = render(0., 0., 1.);
        let raised = side
            .pins
            .iter()
            .find(|p| p.point.serial == "raised")
            .unwrap();
        assert!(raised.foot_y - raised.y > 40.);
        assert_eq!(side.pins.row_data(2).unwrap().point.serial, "near");
        assert_eq!(
            render(180., 0., 1.).pins.row_data(0).unwrap().point.serial,
            "near"
        );
        let top = render(0., 90., 1.);
        assert!(top.pins.iter().all(|p| (p.foot_y - p.y).abs() < 0.001));
        let zoomed = render(0., 0., 2.);
        let high = zoomed
            .pins
            .iter()
            .find(|p| p.point.serial == "raised")
            .unwrap();
        assert!(((high.foot_y - high.y) / (raised.foot_y - raised.y) - 2.).abs() < 0.001);
    }
}
