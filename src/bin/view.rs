use std::{
    env, fs,
    path::{Path, PathBuf},
};

use bevy::{gltf::GltfAssetLabel, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};

#[derive(Debug, Clone, Copy, Resource)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    fn new(point: Vec3) -> Self {
        Self {
            min: point,
            max: point,
        }
    }

    fn include(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    fn size(self) -> Vec3 {
        self.max - self.min
    }

    fn radius(self) -> f32 {
        self.size().length() * 0.5
    }
}

#[derive(Debug, Clone, Resource)]
struct ViewerAsset {
    file_name: String,
    scene_index: usize,
}

fn main() {
    let path = match env::args_os().nth(1).map(PathBuf::from) {
        Some(path) => path,
        None => {
            eprintln!("usage: cargo run --bin view -- <path-to-file.glb>");
            std::process::exit(1);
        }
    };

    let absolute_path = match fs::canonicalize(&path) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("error: failed to resolve {}: {error}", path.display());
            std::process::exit(1);
        }
    };

    let Some(asset_dir) = absolute_path.parent().map(Path::to_path_buf) else {
        eprintln!("error: {} has no parent directory", absolute_path.display());
        std::process::exit(1);
    };

    let Some(file_name) = absolute_path
        .file_name()
        .and_then(|file_name| file_name.to_str())
        .map(str::to_owned)
    else {
        eprintln!("error: GLB path must end with a valid UTF-8 file name");
        std::process::exit(1);
    };

    let bounded_scene = match compute_bounds(&absolute_path) {
        Ok(Some(bounded_scene)) => bounded_scene,
        Ok(None) => {
            eprintln!(
                "error: no mesh vertex positions found in {}",
                path.display()
            );
            std::process::exit(1);
        }
        Err(error) => {
            eprintln!("error: failed to read {}: {error}", path.display());
            std::process::exit(1);
        }
    };

    App::new()
        .insert_resource(ClearColor(Color::srgb(0.02, 0.02, 0.025)))
        .insert_resource(bounded_scene.bounds)
        .insert_resource(ViewerAsset {
            file_name,
            scene_index: bounded_scene.scene_index,
        })
        .add_plugins(DefaultPlugins.set(AssetPlugin {
            file_path: asset_dir.to_string_lossy().into_owned(),
            ..default()
        }))
        .add_plugins(PanOrbitCameraPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, draw_axes)
        .run();
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    bounds: Res<Bounds>,
    asset: Res<ViewerAsset>,
) {
    let bounds = *bounds;
    let center = bounds.center();
    let radius = bounds.radius().max(1.0);
    let distance = radius * 3.0;
    // let direction = Vec3::new(1.0, 0.6, 1.0).normalize();
    let direction = Vec3::new(0.0, 0.0, 1.0).normalize();
    let camera_position = center + direction * distance;

    commands.spawn(WorldAssetRoot(asset_server.load(
        GltfAssetLabel::Scene(asset.scene_index).from_asset(asset.file_name.clone()))),
    ).insert(bevy_geo_frames::GeoRotation::absolute(bevy_geo_frames::GeoFrame::ECEF, bevy::math::DQuat::IDENTITY));

    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            near: (radius / 10_000.0).max(0.01),
            far: distance + radius * 4.0,
            ..default()
        }),
        AmbientLight {
            color: Color::WHITE,
            brightness: 600.0,
            ..default()
        },
        Transform::from_translation(camera_position).looking_at(center, Vec3::Y),
        PanOrbitCamera {
            focus: center,
            radius: Some(distance),
            target_focus: center,
            target_radius: distance,
            ..default()
        },
    ));

    commands.spawn((
        DirectionalLight {
            illuminance: 10_000.0,
            shadows_enabled: false,
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.8, -0.8, -0.2)),
    ));
}

fn draw_axes(mut gizmos: Gizmos, bounds: Res<Bounds>) {
    let center = bounds.center();
    let length = bounds.radius().max(1.0) * 1.5;

    gizmos.line(
        center,
        center + Vec3::X * length,
        Color::srgb(1.0, 0.0, 0.0),
    );
    gizmos.line(
        center,
        center + Vec3::Y * length,
        Color::srgb(0.0, 1.0, 0.0),
    );
    gizmos.line(
        center,
        center + Vec3::Z * length,
        Color::srgb(0.0, 0.35, 1.0),
    );
}

#[derive(Debug, Clone, Copy)]
struct BoundedScene {
    scene_index: usize,
    bounds: Bounds,
}

fn compute_bounds(path: &Path) -> Result<Option<BoundedScene>, gltf::Error> {
    let (document, buffers, _) = gltf::import(path)?;

    if let Some(scene) = document.default_scene() {
        let scene_index = scene.index();
        let mut bounds = None;

        for node in scene.nodes() {
            visit_node(node, Mat4::IDENTITY, &buffers, &mut bounds);
        }

        return Ok(bounds.map(|bounds| BoundedScene {
            scene_index,
            bounds,
        }));
    }

    let Some(scene) = document.scenes().next() else {
        return Ok(None);
    };

    let scene_index = scene.index();
    let mut bounds = None;

    for node in scene.nodes() {
        visit_node(node, Mat4::IDENTITY, &buffers, &mut bounds);
    }

    Ok(bounds.map(|bounds| BoundedScene {
        scene_index,
        bounds,
    }))
}

fn visit_node(
    node: gltf::Node<'_>,
    parent_transform: Mat4,
    buffers: &[gltf::buffer::Data],
    bounds: &mut Option<Bounds>,
) {
    let local_transform = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world_transform = parent_transform * local_transform;

    if let Some(mesh) = node.mesh() {
        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };

            for position in positions {
                let point = world_transform.transform_point3(Vec3::from_array(position));

                match bounds {
                    Some(bounds) => bounds.include(point),
                    None => *bounds = Some(Bounds::new(point)),
                }
            }
        }
    }

    for child in node.children() {
        visit_node(child, world_transform, buffers, bounds);
    }
}
