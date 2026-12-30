//! ROLCHAR version 1. A length-prefixed ROLMESH is followed by the mesh bind transform,
//! rig, weights, two anchors, clip records, role indices and walk stride. All numeric
//! fields are little-endian. Indices and short counts are u16, and key counts are u32.

use super::{
    Anchor, Channel, Clip, CookedCharacter, Interpolation, Joint, Key, Marker, RigNode,
    SkinWeights, Track, Transform,
};
use crate::bytes::{Reader, invalid, write_text};
use crate::{CookedError, CookedMesh};

const MAGIC: &[u8; 8] = b"ROLCHAR\0";
const VERSION: u32 = 1;

impl CookedCharacter {
    pub fn encode(&self) -> Result<Vec<u8>, CookedError> {
        self.check()?;
        self.encode_file()
    }

    fn encode_file(&self) -> Result<Vec<u8>, CookedError> {
        let mesh = self.mesh.encode();
        let mesh_size =
            u32::try_from(mesh.len()).map_err(|_| invalid("character mesh", "exceeds 4 GiB"))?;
        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&mesh_size.to_le_bytes());
        out.extend_from_slice(&mesh);
        write_transform(&mut out, self.mesh_bind);
        write_u16(&mut out, self.nodes.len() as u16);
        for node in &self.nodes {
            write_u16(&mut out, node.parent.unwrap_or(u16::MAX));
            write_transform(&mut out, node.rest);
        }
        write_u16(&mut out, self.joints.len() as u16);
        for joint in &self.joints {
            write_u16(&mut out, joint.node);
            write_values(&mut out, joint.inverse_bind);
        }
        for vertex in &self.weights {
            for joint in vertex.joints {
                write_u16(&mut out, joint);
            }
            write_values(&mut out, vertex.weights);
        }
        for anchor in [self.camera, self.hand] {
            write_u16(&mut out, anchor.node);
            write_transform(&mut out, anchor.offset);
        }
        write_u16(&mut out, self.clips.len() as u16);
        for clip in &self.clips {
            write_text(&mut out, &clip.source_name);
            write_values(&mut out, [clip.duration]);
            write_u16(&mut out, clip.channels.len() as u16);
            for channel in &clip.channels {
                write_u16(&mut out, channel.node);
                write_u16(
                    &mut out,
                    u16::from(channel.interpolation == Interpolation::Linear),
                );
                write_u16(&mut out, channel.track.code());
                match &channel.track {
                    Track::Translation(keys) => write_keys(&mut out, keys, |value| value),
                    Track::Rotation(keys) => write_keys(&mut out, keys, |value| value),
                    Track::Scale(keys) => write_keys(&mut out, keys, |value| [value]),
                }
            }
            write_u16(&mut out, clip.markers.len() as u16);
            for marker in &clip.markers {
                write_text(&mut out, &marker.name);
                write_values(&mut out, [marker.time]);
            }
        }
        for clip in self.roles {
            write_u16(&mut out, clip);
        }
        write_values(&mut out, [self.walk_stride]);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, CookedError> {
        let mut r = Reader::new(bytes);
        r.preamble(MAGIC, "cooked character", VERSION)?;
        let mesh_size = r.u32("character mesh size")? as usize;
        let mesh = CookedMesh::decode(r.take(mesh_size, "character mesh")?)?;
        let mesh_bind = read_transform(&mut r)?;
        let nodes = read_short_list(&mut r, 34, "rig nodes", |r| {
            let parent = r.u16("node parent")?;
            Ok(RigNode {
                parent: (parent != u16::MAX).then_some(parent),
                rest: read_transform(r)?,
            })
        })?;
        let joints = read_short_list(&mut r, 66, "skin joints", |r| {
            Ok(Joint {
                node: r.u16("joint node")?,
                inverse_bind: read_values(r, "inverse bind matrix")?,
            })
        })?;
        let weights = read_list(&mut r, mesh.vertices.len(), 24, "skin weights", |r| {
            Ok(SkinWeights {
                joints: read_indices(r, "vertex joints")?,
                weights: read_values(r, "vertex weights")?,
            })
        })?;
        let camera = read_anchor(&mut r)?;
        let hand = read_anchor(&mut r)?;
        let clips = read_short_list(&mut r, 10, "clips", read_clip)?;
        let roles = read_indices(&mut r, "clip roles")?;
        let walk_stride = r.f32("walk stride")?;
        r.end("cooked character")?;
        let character = Self {
            mesh,
            mesh_bind,
            nodes,
            joints,
            weights,
            camera,
            hand,
            clips,
            roles,
            walk_stride,
        };
        character.check()?;
        Ok(character)
    }
}

fn read_clip(r: &mut Reader<'_>) -> Result<Clip, CookedError> {
    let source_name = r.text("source clip name")?;
    let duration = r.f32("clip duration")?;
    let channels = read_short_list(r, 10, "animation channels", |r| {
        let node = r.u16("channel node")?;
        let interpolation = match r.u16("interpolation")? {
            0 => Interpolation::Step,
            1 => Interpolation::Linear,
            mode => {
                return Err(invalid(
                    "animation interpolation",
                    format!("unknown mode {mode}"),
                ));
            }
        };
        let track = match r.u16("track kind")? {
            0 => Track::Translation(read_keys(r, |value| value)?),
            1 => Track::Rotation(read_keys(r, |value| value)?),
            2 => Track::Scale(read_keys(r, |[value]| value)?),
            kind => return Err(invalid("animation track", format!("unknown kind {kind}"))),
        };
        Ok(Channel {
            node,
            interpolation,
            track,
        })
    })?;
    let markers = read_short_list(r, 6, "clip markers", |r| {
        Ok(Marker {
            name: r.text("marker name")?,
            time: r.f32("marker time")?,
        })
    })?;
    Ok(Clip {
        source_name,
        duration,
        channels,
        markers,
    })
}

fn read_short_list<T>(
    r: &mut Reader<'_>,
    size: usize,
    what: &'static str,
    read: impl FnMut(&mut Reader<'_>) -> Result<T, CookedError>,
) -> Result<Vec<T>, CookedError> {
    let count = usize::from(r.u16(what)?);
    read_list(r, count, size, what, read)
}

fn read_list<T>(
    r: &mut Reader<'_>,
    count: usize,
    size: usize,
    what: &'static str,
    mut read: impl FnMut(&mut Reader<'_>) -> Result<T, CookedError>,
) -> Result<Vec<T>, CookedError> {
    if count > r.left() / size {
        return Err(invalid(
            what,
            format!("{count} entries exceed the remaining {} bytes", r.left()),
        ));
    }
    (0..count).map(|_| read(r)).collect()
}

fn read_keys<const N: usize, T>(
    r: &mut Reader<'_>,
    convert: impl Fn([f32; N]) -> T,
) -> Result<Vec<Key<T>>, CookedError> {
    let count = r.u32("key count")? as usize;
    read_list(r, count, 4 * (N + 1), "animation keys", |r| {
        Ok(Key {
            time: r.f32("key time")?,
            value: convert(read_values(r, "key value")?),
        })
    })
}

fn write_keys<const N: usize, T: Copy>(
    out: &mut Vec<u8>,
    keys: &[Key<T>],
    convert: impl Fn(T) -> [f32; N],
) {
    out.extend_from_slice(&(keys.len() as u32).to_le_bytes());
    for key in keys {
        write_values(out, [key.time]);
        write_values(out, convert(key.value));
    }
}

fn read_indices(r: &mut Reader<'_>, what: &'static str) -> Result<[u16; 4], CookedError> {
    Ok([r.u16(what)?, r.u16(what)?, r.u16(what)?, r.u16(what)?])
}

fn read_values<const N: usize>(
    r: &mut Reader<'_>,
    what: &'static str,
) -> Result<[f32; N], CookedError> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = r.f32(what)?;
    }
    Ok(values)
}

fn write_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn write_values<const N: usize>(out: &mut Vec<u8>, values: [f32; N]) {
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn read_transform(r: &mut Reader<'_>) -> Result<Transform, CookedError> {
    Ok(Transform {
        translation: read_values(r, "translation")?,
        rotation: read_values(r, "rotation")?,
        scale: r.f32("scale")?,
    })
}

fn write_transform(out: &mut Vec<u8>, value: Transform) {
    write_values(out, value.translation);
    write_values(out, value.rotation);
    write_values(out, [value.scale]);
}

fn read_anchor(r: &mut Reader<'_>) -> Result<Anchor, CookedError> {
    Ok(Anchor {
        node: r.u16("anchor node")?,
        offset: read_transform(r)?,
    })
}

#[cfg(test)]
mod tests;
