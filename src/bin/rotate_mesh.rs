use std::{
    collections::HashSet,
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use glam::{EulerRot, Quat, Vec3, Vec4};
use serde_json::{Value, json};

const GLB_MAGIC: u32 = 0x4654_6c67;
const GLB_VERSION: u32 = 2;
const JSON_CHUNK: u32 = 0x4e4f_534a;
const BIN_CHUNK: u32 = 0x004e_4942;
const COMPONENT_TYPE_F32: u64 = 5126;

#[derive(Debug)]
struct Args {
    input: PathBuf,
    output: PathBuf,
    rotation_degrees: Vec3,
}

#[derive(Debug)]
struct Glb {
    json: Value,
    bin: Vec<u8>,
}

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
struct RotateStats {
    positions: usize,
    normals: usize,
    tangents: usize,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = parse_args()?;
    let rotation = Quat::from_euler(
        EulerRot::XYZ,
        args.rotation_degrees.x.to_radians(),
        args.rotation_degrees.y.to_radians(),
        args.rotation_degrees.z.to_radians(),
    );

    let mut glb = read_glb(&args.input)?;
    let stats = rotate_mesh_data(&mut glb, rotation)?;
    write_glb(&args.output, &glb)?;

    println!("Input: {}", args.input.display());
    println!("Output: {}", args.output.display());
    println!(
        "Rotation: X {:.3} deg, Y {:.3} deg, Z {:.3} deg",
        args.rotation_degrees.x, args.rotation_degrees.y, args.rotation_degrees.z
    );
    println!("Positions rotated: {}", stats.positions);
    println!("Normals rotated: {}", stats.normals);
    println!("Tangents rotated: {}", stats.tangents);

    Ok(())
}

fn parse_args() -> Result<Args, Box<dyn Error>> {
    let mut raw_args = env::args_os().skip(1);
    let input = raw_args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: cargo run --bin rotate_mesh -- <input.glb> <output.glb> [--x DEG] [--y DEG] [--z DEG]")?;
    let output = raw_args
        .next()
        .map(PathBuf::from)
        .ok_or("usage: cargo run --bin rotate_mesh -- <input.glb> <output.glb> [--x DEG] [--y DEG] [--z DEG]")?;

    let mut rotation_degrees = Vec3::ZERO;
    let args: Vec<_> = raw_args.collect();
    let mut index = 0;

    while index < args.len() {
        let flag = args[index]
            .to_str()
            .ok_or("arguments must be valid UTF-8")?;
        index += 1;

        let value = args
            .get(index)
            .ok_or_else(|| format!("missing value after {flag}"))?
            .to_str()
            .ok_or("arguments must be valid UTF-8")?
            .parse::<f32>()?;
        index += 1;

        match flag {
            "--x" | "-x" => rotation_degrees.x = value,
            "--y" | "-y" => rotation_degrees.y = value,
            "--z" | "-z" => rotation_degrees.z = value,
            _ => return Err(format!("unknown option {flag}").into()),
        }
    }

    Ok(Args {
        input,
        output,
        rotation_degrees,
    })
}

fn read_glb(path: &Path) -> Result<Glb, Box<dyn Error>> {
    let bytes = fs::read(path)?;

    if bytes.len() < 12 {
        return Err("file is too small to be a GLB".into());
    }

    let magic = read_u32(&bytes, 0)?;
    let version = read_u32(&bytes, 4)?;
    let declared_length = read_u32(&bytes, 8)? as usize;

    if magic != GLB_MAGIC {
        return Err("input is not a GLB file".into());
    }

    if version != GLB_VERSION {
        return Err(format!("unsupported GLB version {version}; expected 2").into());
    }

    if declared_length != bytes.len() {
        return Err(format!(
            "GLB header length {declared_length} does not match file length {}",
            bytes.len()
        )
        .into());
    }

    let mut offset = 12;
    let mut json_chunk = None;
    let mut bin_chunk = None;

    while offset < bytes.len() {
        if offset + 8 > bytes.len() {
            return Err("truncated GLB chunk header".into());
        }

        let chunk_length = read_u32(&bytes, offset)? as usize;
        let chunk_type = read_u32(&bytes, offset + 4)?;
        offset += 8;

        let chunk_end = offset
            .checked_add(chunk_length)
            .ok_or("GLB chunk length overflow")?;

        if chunk_end > bytes.len() {
            return Err("truncated GLB chunk data".into());
        }

        match chunk_type {
            JSON_CHUNK => json_chunk = Some(bytes[offset..chunk_end].to_vec()),
            BIN_CHUNK => bin_chunk = Some(bytes[offset..chunk_end].to_vec()),
            _ => {}
        }

        offset = chunk_end;
    }

    let json_bytes = json_chunk.ok_or("GLB is missing a JSON chunk")?;
    let json = serde_json::from_slice(&json_bytes)?;
    let bin = bin_chunk.ok_or("GLB is missing a BIN chunk")?;

    Ok(Glb { json, bin })
}

fn write_glb(path: &Path, glb: &Glb) -> Result<(), Box<dyn Error>> {
    let mut json_bytes = serde_json::to_vec(&glb.json)?;
    pad_to_4_bytes(&mut json_bytes, b' ');

    let mut bin = glb.bin.clone();
    pad_to_4_bytes(&mut bin, 0);

    let total_length = 12 + 8 + json_bytes.len() + 8 + bin.len();
    if total_length > u32::MAX as usize {
        return Err("output GLB is too large".into());
    }

    let mut bytes = Vec::with_capacity(total_length);
    write_u32(&mut bytes, GLB_MAGIC);
    write_u32(&mut bytes, GLB_VERSION);
    write_u32(&mut bytes, total_length as u32);
    write_u32(&mut bytes, json_bytes.len() as u32);
    write_u32(&mut bytes, JSON_CHUNK);
    bytes.extend(json_bytes);
    write_u32(&mut bytes, bin.len() as u32);
    write_u32(&mut bytes, BIN_CHUNK);
    bytes.extend(bin);

    fs::write(path, bytes)?;
    Ok(())
}

fn rotate_mesh_data(glb: &mut Glb, rotation: Quat) -> Result<RotateStats, Box<dyn Error>> {
    let mut position_accessors = HashSet::new();
    let mut normal_accessors = HashSet::new();
    let mut tangent_accessors = HashSet::new();

    for mesh in json_array(&glb.json, "meshes")? {
        for primitive in json_array(mesh, "primitives")? {
            let Some(attributes) = primitive.get("attributes").and_then(Value::as_object) else {
                continue;
            };

            if let Some(index) = attributes.get("POSITION").and_then(Value::as_u64) {
                position_accessors.insert(index as usize);
            }

            if let Some(index) = attributes.get("NORMAL").and_then(Value::as_u64) {
                normal_accessors.insert(index as usize);
            }

            if let Some(index) = attributes.get("TANGENT").and_then(Value::as_u64) {
                tangent_accessors.insert(index as usize);
            }
        }
    }

    let mut stats = RotateStats::default();

    for accessor_index in position_accessors {
        let bounds = rotate_vec3_accessor(glb, accessor_index, rotation, true)?;
        stats.positions += accessor_count(&glb.json, accessor_index)?;
        set_accessor_bounds(&mut glb.json, accessor_index, bounds)?;
    }

    for accessor_index in normal_accessors {
        rotate_vec3_accessor(glb, accessor_index, rotation, false)?;
        stats.normals += accessor_count(&glb.json, accessor_index)?;
    }

    for accessor_index in tangent_accessors {
        rotate_vec4_xyz_accessor(glb, accessor_index, rotation)?;
        stats.tangents += accessor_count(&glb.json, accessor_index)?;
    }

    Ok(stats)
}

fn rotate_vec3_accessor(
    glb: &mut Glb,
    accessor_index: usize,
    rotation: Quat,
    track_bounds: bool,
) -> Result<Bounds, Box<dyn Error>> {
    let view = accessor_view(&glb.json, accessor_index, 3)?;
    let mut bounds: Option<Bounds> = None;

    for vertex_index in 0..view.count {
        let offset = view.byte_offset + vertex_index * view.byte_stride;
        let original = read_vec3(&glb.bin, offset)?;
        let rotated = rotation * original;
        let rotated = if track_bounds {
            rotated
        } else {
            rotated.normalize_or_zero()
        };

        write_vec3(&mut glb.bin, offset, rotated)?;

        if track_bounds {
            match &mut bounds {
                Some(bounds) => bounds.include(rotated),
                None => bounds = Some(Bounds::new(rotated)),
            }
        }
    }

    if track_bounds {
        bounds.ok_or_else(|| format!("POSITION accessor {accessor_index} has no vertices").into())
    } else {
        Ok(Bounds::new(Vec3::ZERO))
    }
}

fn rotate_vec4_xyz_accessor(
    glb: &mut Glb,
    accessor_index: usize,
    rotation: Quat,
) -> Result<(), Box<dyn Error>> {
    let view = accessor_view(&glb.json, accessor_index, 4)?;

    for vertex_index in 0..view.count {
        let offset = view.byte_offset + vertex_index * view.byte_stride;
        let original = read_vec4(&glb.bin, offset)?;
        let rotated_xyz = (rotation * original.truncate()).normalize_or_zero();
        write_vec4(
            &mut glb.bin,
            offset,
            Vec4::new(rotated_xyz.x, rotated_xyz.y, rotated_xyz.z, original.w),
        )?;
    }

    Ok(())
}

#[derive(Debug, Clone, Copy)]
struct AccessorView {
    byte_offset: usize,
    byte_stride: usize,
    count: usize,
}

fn accessor_view(
    json: &Value,
    accessor_index: usize,
    expected_components: usize,
) -> Result<AccessorView, Box<dyn Error>> {
    let accessors = json_array(json, "accessors")?;
    let accessor = accessors
        .get(accessor_index)
        .ok_or_else(|| format!("accessor {accessor_index} does not exist"))?;

    if accessor.get("sparse").is_some() {
        return Err(
            format!("accessor {accessor_index} uses sparse data, which is not supported").into(),
        );
    }

    let component_type = required_u64(accessor, "componentType")?;
    if component_type != COMPONENT_TYPE_F32 {
        return Err(format!("accessor {accessor_index} is not FLOAT data").into());
    }

    let accessor_type = required_str(accessor, "type")?;
    let actual_components = match accessor_type {
        "VEC3" => 3,
        "VEC4" => 4,
        _ => {
            return Err(
                format!("accessor {accessor_index} has unsupported type {accessor_type}").into(),
            );
        }
    };

    if actual_components != expected_components {
        return Err(format!(
            "accessor {accessor_index} has {actual_components} components, expected {expected_components}"
        )
        .into());
    }

    let buffer_view_index = required_u64(accessor, "bufferView")? as usize;
    let buffer_views = json_array(json, "bufferViews")?;
    let buffer_view = buffer_views
        .get(buffer_view_index)
        .ok_or_else(|| format!("bufferView {buffer_view_index} does not exist"))?;

    let buffer_index = buffer_view
        .get("buffer")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if buffer_index != 0 {
        return Err("only GLBs with mesh data in buffer 0 are supported".into());
    }

    let accessor_byte_offset = optional_usize(accessor, "byteOffset")?.unwrap_or(0);
    let buffer_view_byte_offset = optional_usize(buffer_view, "byteOffset")?.unwrap_or(0);
    let count = required_u64(accessor, "count")? as usize;
    let packed_stride = expected_components * size_of::<f32>();
    let byte_stride = optional_usize(buffer_view, "byteStride")?.unwrap_or(packed_stride);

    if byte_stride < packed_stride {
        return Err(format!("bufferView {buffer_view_index} stride is too small").into());
    }

    Ok(AccessorView {
        byte_offset: buffer_view_byte_offset + accessor_byte_offset,
        byte_stride,
        count,
    })
}

fn accessor_count(json: &Value, accessor_index: usize) -> Result<usize, Box<dyn Error>> {
    let accessors = json_array(json, "accessors")?;
    let accessor = accessors
        .get(accessor_index)
        .ok_or_else(|| format!("accessor {accessor_index} does not exist"))?;

    Ok(required_u64(accessor, "count")? as usize)
}

fn set_accessor_bounds(
    json: &mut Value,
    accessor_index: usize,
    bounds: Bounds,
) -> Result<(), Box<dyn Error>> {
    let accessors = json
        .get_mut("accessors")
        .and_then(Value::as_array_mut)
        .ok_or("GLB JSON is missing accessors array")?;
    let accessor = accessors
        .get_mut(accessor_index)
        .ok_or_else(|| format!("accessor {accessor_index} does not exist"))?;

    accessor["min"] = json!([bounds.min.x, bounds.min.y, bounds.min.z]);
    accessor["max"] = json!([bounds.max.x, bounds.max.y, bounds.max.z]);

    Ok(())
}

fn json_array<'a>(value: &'a Value, field: &str) -> Result<&'a Vec<Value>, Box<dyn Error>> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("GLB JSON is missing {field} array").into())
}

fn required_u64(value: &Value, field: &str) -> Result<u64, Box<dyn Error>> {
    value
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("JSON object is missing integer field {field}").into())
}

fn required_str<'a>(value: &'a Value, field: &str) -> Result<&'a str, Box<dyn Error>> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("JSON object is missing string field {field}").into())
}

fn optional_usize(value: &Value, field: &str) -> Result<Option<usize>, Box<dyn Error>> {
    value
        .get(field)
        .map(|value| {
            value
                .as_u64()
                .map(|value| value as usize)
                .ok_or_else(|| format!("field {field} must be an integer"))
        })
        .transpose()
        .map_err(Into::into)
}

fn read_vec3(bytes: &[u8], offset: usize) -> Result<Vec3, Box<dyn Error>> {
    Ok(Vec3::new(
        read_f32(bytes, offset)?,
        read_f32(bytes, offset + 4)?,
        read_f32(bytes, offset + 8)?,
    ))
}

fn write_vec3(bytes: &mut [u8], offset: usize, value: Vec3) -> Result<(), Box<dyn Error>> {
    write_f32(bytes, offset, value.x)?;
    write_f32(bytes, offset + 4, value.y)?;
    write_f32(bytes, offset + 8, value.z)?;
    Ok(())
}

fn read_vec4(bytes: &[u8], offset: usize) -> Result<Vec4, Box<dyn Error>> {
    Ok(Vec4::new(
        read_f32(bytes, offset)?,
        read_f32(bytes, offset + 4)?,
        read_f32(bytes, offset + 8)?,
        read_f32(bytes, offset + 12)?,
    ))
}

fn write_vec4(bytes: &mut [u8], offset: usize, value: Vec4) -> Result<(), Box<dyn Error>> {
    write_f32(bytes, offset, value.x)?;
    write_f32(bytes, offset + 4, value.y)?;
    write_f32(bytes, offset + 8, value.z)?;
    write_f32(bytes, offset + 12, value.w)?;
    Ok(())
}

fn read_f32(bytes: &[u8], offset: usize) -> Result<f32, Box<dyn Error>> {
    let end = offset.checked_add(4).ok_or("byte offset overflow")?;
    let slice = bytes
        .get(offset..end)
        .ok_or("accessor data is outside the BIN chunk")?;
    Ok(f32::from_le_bytes(slice.try_into()?))
}

fn write_f32(bytes: &mut [u8], offset: usize, value: f32) -> Result<(), Box<dyn Error>> {
    let end = offset.checked_add(4).ok_or("byte offset overflow")?;
    let slice = bytes
        .get_mut(offset..end)
        .ok_or("accessor data is outside the BIN chunk")?;
    slice.copy_from_slice(&value.to_le_bytes());
    Ok(())
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, Box<dyn Error>> {
    let end = offset.checked_add(4).ok_or("byte offset overflow")?;
    let slice = bytes
        .get(offset..end)
        .ok_or("unexpected end of file while reading u32")?;
    Ok(u32::from_le_bytes(slice.try_into()?))
}

fn write_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend(value.to_le_bytes());
}

fn pad_to_4_bytes(bytes: &mut Vec<u8>, padding: u8) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(padding);
    }
}
