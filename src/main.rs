use std::{env, error::Error, path::PathBuf};

use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy)]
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
}

#[derive(Debug, Default)]
struct Stats {
    nodes: usize,
    mesh_instances: usize,
    primitives: usize,
    vertices: usize,
    bounds: Option<Bounds>,
}

impl Stats {
    fn include_point(&mut self, point: Vec3) {
        match &mut self.bounds {
            Some(bounds) => bounds.include(point),
            None => self.bounds = Some(Bounds::new(point)),
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: cargo run -- <path-to-file.glb>")?;

    let (document, buffers, _) = gltf::import(&path)?;
    let mut stats = Stats::default();

    if let Some(scene) = document.default_scene() {
        for node in scene.nodes() {
            visit_node(node, Mat4::IDENTITY, &buffers, &mut stats);
        }
    } else {
        for scene in document.scenes() {
            for node in scene.nodes() {
                visit_node(node, Mat4::IDENTITY, &buffers, &mut stats);
            }
        }
    }

    println!("File: {}", path.display());
    println!("Nodes visited: {}", stats.nodes);
    println!("Mesh instances: {}", stats.mesh_instances);
    println!("Primitives with positions: {}", stats.primitives);
    println!("Vertices scanned: {}", stats.vertices);

    if let Some(bounds) = stats.bounds {
        println!();
        println!("Bounds:");
        println!(
            "  X: min {:>12.6}, max {:>12.6}",
            bounds.min.x, bounds.max.x
        );
        println!(
            "  Y: min {:>12.6}, max {:>12.6}",
            bounds.min.y, bounds.max.y
        );
        println!(
            "  Z: min {:>12.6}, max {:>12.6}",
            bounds.min.z, bounds.max.z
        );
    } else {
        println!();
        println!("No mesh vertex positions found.");
    }

    Ok(())
}

fn visit_node(
    node: gltf::Node<'_>,
    parent_transform: Mat4,
    buffers: &[gltf::buffer::Data],
    stats: &mut Stats,
) {
    stats.nodes += 1;

    let local_transform = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world_transform = parent_transform * local_transform;

    if let Some(mesh) = node.mesh() {
        stats.mesh_instances += 1;

        for primitive in mesh.primitives() {
            let reader = primitive.reader(|buffer| Some(&buffers[buffer.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };

            stats.primitives += 1;

            for position in positions {
                let point = world_transform.transform_point3(Vec3::from_array(position));
                stats.vertices += 1;
                stats.include_point(point);
            }
        }
    }

    for child in node.children() {
        visit_node(child, world_transform, buffers, stats);
    }
}
