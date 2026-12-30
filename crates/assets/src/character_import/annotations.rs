//! The authoring data next to a skinned GLB. Clip names may differ between exporters;
//! the roles and marker names are the vocabulary the client loads from cooked data.

use std::collections::BTreeMap;

use gltf::json::{Value, deserialize::from_slice};
use rol_cooked::character::{Marker, Role};

pub(super) struct Annotations {
    pub camera: String,
    pub hand: String,
    pub roles: [String; 4],
    pub walk_stride: f32,
    pub markers: BTreeMap<String, Vec<Marker>>,
}

impl Annotations {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let value: Value =
            from_slice(bytes).map_err(|error| format!("character annotations: {error}"))?;
        let object = value
            .as_object()
            .ok_or("character annotations must be a JSON object")?;
        for key in object.keys() {
            if ![
                "version",
                "camera",
                "hand",
                "roles",
                "walk_stride",
                "markers",
            ]
            .contains(&key.as_str())
            {
                return Err(format!("unknown character annotation {key:?}"));
            }
        }
        if value["version"].as_u64() != Some(1) {
            return Err("expected character annotation version 1".to_owned());
        }
        let camera = name(&value["camera"], "camera")?;
        let hand = name(&value["hand"], "hand")?;
        let walk_stride = number(&value["walk_stride"], "walk_stride")?;
        let roles = read_roles(&value["roles"])?;
        let markers = read_markers(&value["markers"])?;
        Ok(Self {
            camera,
            hand,
            roles,
            walk_stride,
            markers,
        })
    }
}

fn name(value: &Value, field: &str) -> Result<String, String> {
    let name = value
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("expected a nonempty name for {field}"))?;
    Ok(name.to_owned())
}

fn number(value: &Value, field: &str) -> Result<f32, String> {
    value
        .as_f64()
        .map(|value| value as f32)
        .filter(|value| value.is_finite())
        .ok_or_else(|| format!("expected a finite number for {field}"))
}

fn read_roles(value: &Value) -> Result<[String; 4], String> {
    let object = value
        .as_object()
        .ok_or("roles must map role names to source clip names")?;
    if object.len() != Role::ALL.len() {
        return Err("expected the idle, walk, attack and death roles".to_owned());
    }
    let mut roles = [const { String::new() }; 4];
    for role in Role::ALL {
        roles[role as usize] = name(&value[role.name()], role.name())?;
    }
    Ok(roles)
}

fn read_markers(value: &Value) -> Result<BTreeMap<String, Vec<Marker>>, String> {
    let clips = value
        .as_object()
        .ok_or("markers must map source clip names to marker arrays")?;
    clips
        .iter()
        .map(|(source, entries)| {
            let entries = entries
                .as_array()
                .ok_or_else(|| format!("expected a marker array for clip {source:?}"))?;
            let mut markers = Vec::new();
            for entry in entries {
                if !entry.as_object().is_some_and(|entry| entry.len() == 2) {
                    return Err(format!(
                        "each marker of clip {source:?} has a name and a time"
                    ));
                }
                markers.push(Marker {
                    name: name(&entry["name"], "marker name")?,
                    time: number(&entry["time"], "marker time")?,
                });
            }
            markers.sort_by(|left, right| left.time.total_cmp(&right.time));
            Ok((source.clone(), markers))
        })
        .collect()
}
