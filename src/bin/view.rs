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

#[derive(Debug, Clone, Resource)]
struct ViewerOptions {
    axes_as_child: bool,
}

fn main() {
    let (path, options) = match parse_args() {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("{message}");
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
        .insert_resource(options)
        .add_plugins(DefaultPlugins.set(AssetPlugin {
            file_path: asset_dir.to_string_lossy().into_owned(),
            ..default()
        }))
        .add_plugins(bevy_geo_frames::GeoFramePlugin {
            origin: Some(bevy_geo_frames::GeoOrigin::new_from_degrees(0.0, 0.0, 0.0)),
            ..default()
        })
        .add_plugins(bevy_inspector_egui::bevy_egui::EguiPlugin::default())
        .add_plugins(bevy_inspector_egui::quick::WorldInspectorPlugin::new())
        .add_plugins(PanOrbitCameraPlugin)
        .add_systems(Startup, setup)
        .add_systems(Update, draw_axes.run_if(axes_use_gizmos))
        .run();
}

fn parse_args() -> Result<(PathBuf, ViewerOptions), String> {
    let mut raw_args = env::args_os();
    raw_args.next();

    let path = raw_args.next().map(PathBuf::from).ok_or_else(|| {
        "usage: cargo run --bin view -- <path-to-file.glb> [--axes-child]".to_owned()
    })?;

    let mut options = ViewerOptions {
        axes_as_child: false,
    };

    for arg in raw_args {
        let flag = arg
            .to_str()
            .ok_or_else(|| "arguments must be valid UTF-8".to_owned())?;

        match flag {
            "--axes-child" => options.axes_as_child = true,
            _ => return Err(format!("unknown option {flag}")),
        }
    }

    Ok((path, options))
}

fn axes_use_gizmos(options: Res<ViewerOptions>) -> bool {
    !options.axes_as_child
}

fn setup(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    bounds: Res<Bounds>,
    asset: Res<ViewerAsset>,
    options: Res<ViewerOptions>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    geo_context: Res<bevy_geo_frames::GeoContext>,
) {
    let bounds = *bounds;
    let center = bounds.center();
    let radius = bounds.radius().max(1.0);
    let distance = radius * 3.0;
    // let direction = Vec3::new(1.0, 0.6, 1.0).normalize();
    let direction = Vec3::new(0.0, 0.0, 1.0).normalize();
    let camera_position = center + direction * distance;

    let scene_root = commands
        .spawn(SceneRoot(asset_server.load(
            GltfAssetLabel::Scene(asset.scene_index).from_asset(asset.file_name.clone()),
        )))
        .insert(bevy_geo_frames::GeoRotation::absolute(
            bevy_geo_frames::GeoFrame::ECEF,
            bevy::math::DQuat::IDENTITY,
        ))
        .id();

    if options.axes_as_child {
        spawn_axis_children(
            &mut commands,
            scene_root,
            bounds.radius().max(1.0) * 1.5,
            &mut meshes,
            &mut materials,
        );
    }

    let t = Transform::from_translation(camera_position).looking_at(center, Vec3::Y);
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
        bevy_geo_frames::GeoPosition(bevy_geo_frames::GeoFrame::ECEF, bevy::math::DVec3::new(distance.into(), 0.0, 0.0)),
        bevy_geo_frames::GeoRotation::from_bevy(bevy_geo_frames::GeoFrame::ECEF, t.rotation.as_dquat(), &geo_context),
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

fn spawn_axis_children(
    commands: &mut Commands,
    parent: Entity,
    length: f32,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let line_radius = (length * 0.001).max(1.0);
    let cylinder = meshes.add(Cylinder::new(line_radius, length));

    let x_material = materials.add(axis_material(Color::srgb(1.0, 0.0, 0.0)));
    let y_material = materials.add(axis_material(Color::srgb(0.0, 1.0, 0.0)));
    let z_material = materials.add(axis_material(Color::srgb(0.0, 0.35, 1.0)));

    commands.entity(parent).with_children(|parent| {
        parent.spawn((
            Mesh3d(cylinder.clone()),
            MeshMaterial3d(x_material),
            Transform::from_translation(Vec3::X * length * 0.5)
                .with_rotation(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2)),
        ));
        parent.spawn((
            Mesh3d(cylinder.clone()),
            MeshMaterial3d(y_material),
            Transform::from_translation(Vec3::Y * length * 0.5),
        ));
        parent.spawn((
            Mesh3d(cylinder),
            MeshMaterial3d(z_material),
            Transform::from_translation(Vec3::Z * length * 0.5)
                .with_rotation(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
        ));
    });
}

fn axis_material(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        emissive: color.into(),
        unlit: true,
        ..default()
    }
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
