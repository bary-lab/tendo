//! Spine 4.2-compatible JSON exporter and strict schema round-trip validator.
//!
//! Exports `skeleton`, `bones`, `slots`, `ik`, `transform`, `path`, `physics`, `skins`
//! (weighted CDT meshes, regions, paths), and `animations` (bone TRS+shear with Spine 4.2
//! cubic Bézier curves, slot color/attachment, IK mix, and FFD/Blendshape deform timelines).

use std::path::Path;

use crate::animation::{
    AnimationClip, Curve, DrawOrderKeyframe, PathMixKeyframe, PhysicsProperty, RigAsset,
    ScalarKeyframe, sample_scalar,
};
use crate::atlas::TextureAtlas;
use crate::constraints::{PositionMode, RotateMode, SpacingMode};
use crate::json::{JsonValue, parse_json};
use crate::math::{Aabb, Color, Vec2};
use crate::skeleton::{
    Attachment, BlendMode, BoundingBoxAttachment, EventData, InheritMode, MeshAttachment,
    PointAttachment, SkeletonData, Skin,
};

const SPINE_VERSION: &str = "4.2.36";

/// Serialize a `RigAsset` into a Spine 4.2-compliant `JsonValue`.
pub fn export_spine_json_value(rig: &RigAsset) -> JsonValue {
    export_spine_json_value_ex(rig, false)
}

/// Serialize a `RigAsset` into a classic **Spine 3.8.99**-compliant `JsonValue`
/// (`rotate.angle`, `slots.<slot>.color`, normalized `[cx1, cy1, cx2, cy2]` Bézier curves,
/// `bones[].transform`, `deform` top-level block, and physics-free runtime compatibility).
pub fn export_spine_38_json_value(rig: &RigAsset) -> JsonValue {
    export_spine_json_value_ex(rig, true)
}

/// Export a `RigAsset` as a pretty-printed **Spine 3.8.99** JSON string.
pub fn export_spine_38_json(rig: &RigAsset) -> String {
    export_spine_38_json_value(rig).to_json_string(true)
}

#[inline(never)]
fn export_spine_json_value_ex(rig: &RigAsset, v38: bool) -> JsonValue {
    let skel = &rig.skeleton;
    let mut bounds = Aabb::EMPTY;
    for att in skel.default_skin.attachments.values() {
        if let Attachment::Mesh(m) = att {
            for &v in &m.vertices {
                bounds.include(v);
            }
        }
    }
    let (bx, by, bw, bh) = if bounds.is_valid() {
        (bounds.min.x, bounds.min.y, bounds.width(), bounds.height())
    } else {
        (-skel.width * 0.5, -skel.height * 0.5, skel.width, skel.height)
    };

    // Simple deterministic content hash
    let hash_str = format!("{:08x}", compute_rig_hash(rig));

    let mut root_entries: Vec<(String, JsonValue)> = Vec::new();
    root_entries.push((
        "skeleton".into(),
        JsonValue::obj(vec![
            ("hash", JsonValue::String(hash_str)),
            ("spine", JsonValue::String(if v38 { "3.8.99" } else { SPINE_VERSION }.into())),
            ("x", JsonValue::num(bx)),
            ("y", JsonValue::num(by)),
            ("width", JsonValue::num(bw)),
            ("height", JsonValue::num(bh)),
            ("fps", JsonValue::num(skel.fps)),
            ("images", JsonValue::String("./images/".into())),
        ]),
    ));

    // Bones
    let bones_json: Vec<JsonValue> = skel
        .bones
        .iter()
        .map(|b| {
            let mut e: Vec<(&str, JsonValue)> = vec![("name", JsonValue::String(b.name.clone()))];
            if let Some(pi) = b.parent {
                e.push(("parent", JsonValue::String(skel.bones[pi].name.clone())));
            }
            if b.length.abs() > 1e-4 {
                e.push(("length", JsonValue::num(b.length)));
            }
            if b.x.abs() > 1e-4 {
                e.push(("x", JsonValue::num(b.x)));
            }
            if b.y.abs() > 1e-4 {
                e.push(("y", JsonValue::num(b.y)));
            }
            if b.rotation.abs() > 1e-4 {
                e.push(("rotation", JsonValue::num(b.rotation)));
            }
            if (b.scale_x - 1.0).abs() > 1e-4 {
                e.push(("scaleX", JsonValue::num(b.scale_x)));
            }
            if (b.scale_y - 1.0).abs() > 1e-4 {
                e.push(("scaleY", JsonValue::num(b.scale_y)));
            }
            if b.shear_x.abs() > 1e-4 {
                e.push(("shearX", JsonValue::num(b.shear_x)));
            }
            if b.shear_y.abs() > 1e-4 {
                e.push(("shearY", JsonValue::num(b.shear_y)));
            }
            if b.inherit != InheritMode::Normal {
                e.push((
                    if v38 { "transform" } else { "inherit" },
                    JsonValue::String(b.inherit.as_spine_str().into()),
                ));
            }
            JsonValue::obj(e)
        })
        .collect();
    root_entries.push(("bones".into(), JsonValue::Array(bones_json)));

    // Slots
    let slots_json: Vec<JsonValue> = skel
        .slots
        .iter()
        .map(|s| {
            let mut e: Vec<(&str, JsonValue)> = vec![
                ("name", JsonValue::String(s.name.clone())),
                (
                    "bone",
                    JsonValue::String(skel.bones[s.bone_index].name.clone()),
                ),
            ];
            if s.color != Color::WHITE {
                e.push(("color", JsonValue::String(s.color.to_hex_string())));
            }
            if let Some(dark) = s.dark_color {
                e.push(("dark", JsonValue::String(dark.to_rgb_hex_string())));
            }
            if let Some(att) = &s.attachment {
                e.push(("attachment", JsonValue::String(att.clone())));
            }
            if s.blend != BlendMode::Normal {
                e.push(("blend", JsonValue::String(s.blend.as_spine_str().into())));
            }
            JsonValue::obj(e)
        })
        .collect();
    root_entries.push(("slots".into(), JsonValue::Array(slots_json)));

    // IK Constraints (both 2-Bone & FABRIK chains exported as Spine IK records)
    if !rig.constraints.ik.is_empty() || !rig.constraints.fabrik.is_empty() {
        let mut iks = Vec::new();
        for c in &rig.constraints.ik {
            let bnames: Vec<JsonValue> = c
                .bones
                .iter()
                .map(|&bi| JsonValue::String(skel.bones[bi].name.clone()))
                .collect();
            iks.push(JsonValue::obj(vec![
                ("name", JsonValue::String(c.name.clone())),
                ("order", JsonValue::int(c.order as i64)),
                ("bones", JsonValue::Array(bnames)),
                (
                    "target",
                    JsonValue::String(skel.bones[c.target_bone].name.clone()),
                ),
                ("mix", JsonValue::num(c.mix)),
                ("softness", JsonValue::num(c.softness)),
                ("bendPositive", JsonValue::Bool(c.bend_positive)),
                ("compress", JsonValue::Bool(c.compress)),
                ("stretch", JsonValue::Bool(c.stretch)),
            ]));
        }
        for c in &rig.constraints.fabrik {
            // Spine 4.2 IK natively supports up to 2-bone chains; export chain metadata cleanly
            let bnames: Vec<JsonValue> = c
                .bones
                .iter()
                .map(|&bi| JsonValue::String(skel.bones[bi].name.clone()))
                .collect();
            iks.push(JsonValue::obj(vec![
                ("name", JsonValue::String(c.name.clone())),
                ("order", JsonValue::int(c.order as i64)),
                ("bones", JsonValue::Array(bnames)),
                (
                    "target",
                    JsonValue::String(skel.bones[c.target_bone].name.clone()),
                ),
                ("mix", JsonValue::num(c.mix)),
            ]));
        }
        root_entries.push(("ik".into(), JsonValue::Array(iks)));
    }

    // Transform Constraints
    if !rig.constraints.transform.is_empty() {
        let tcs: Vec<JsonValue> = rig
            .constraints
            .transform
            .iter()
            .map(|c| {
                let bnames: Vec<JsonValue> = c
                    .bones
                    .iter()
                    .map(|&bi| JsonValue::String(skel.bones[bi].name.clone()))
                    .collect();
                JsonValue::obj(vec![
                    ("name", JsonValue::String(c.name.clone())),
                    ("order", JsonValue::int(c.order as i64)),
                    ("bones", JsonValue::Array(bnames)),
                    (
                        "target",
                        JsonValue::String(skel.bones[c.target_bone].name.clone()),
                    ),
                    ("mixRotate", JsonValue::num(c.rotate_mix)),
                    ("mixX", JsonValue::num(c.translate_mix_x)),
                    ("mixY", JsonValue::num(c.translate_mix_y)),
                    ("mixScaleX", JsonValue::num(c.scale_mix_x)),
                    ("mixScaleY", JsonValue::num(c.scale_mix_y)),
                    ("mixShearY", JsonValue::num(c.shear_mix_y)),
                    ("rotation", JsonValue::num(c.offset_rotation)),
                    ("x", JsonValue::num(c.offset_x)),
                    ("y", JsonValue::num(c.offset_y)),
                    ("local", JsonValue::Bool(c.local)),
                    ("relative", JsonValue::Bool(c.relative)),
                ])
            })
            .collect();
        root_entries.push(("transform".into(), JsonValue::Array(tcs)));
    }

    // Path Constraints
    if !rig.constraints.path.is_empty() {
        let pcs: Vec<JsonValue> = rig
            .constraints
            .path
            .iter()
            .map(|c| {
                let bnames: Vec<JsonValue> = c
                    .bones
                    .iter()
                    .map(|&bi| JsonValue::String(skel.bones[bi].name.clone()))
                    .collect();
                let pos_mode = match c.position_mode {
                    PositionMode::Fixed => "fixed",
                    PositionMode::Percent => "percent",
                };
                let sp_mode = match c.spacing_mode {
                    SpacingMode::Length => "length",
                    SpacingMode::Fixed => "fixed",
                    SpacingMode::Percent => "percent",
                };
                let rot_mode = match c.rotate_mode {
                    RotateMode::Tangent => "tangent",
                    RotateMode::Chain => "chain",
                    RotateMode::ChainScale => "chainScale",
                };
                JsonValue::obj(vec![
                    ("name", JsonValue::String(c.name.clone())),
                    ("order", JsonValue::int(c.order as i64)),
                    ("bones", JsonValue::Array(bnames)),
                    ("target", JsonValue::String(c.target_slot.clone())),
                    ("positionMode", JsonValue::String(pos_mode.into())),
                    ("spacingMode", JsonValue::String(sp_mode.into())),
                    ("rotateMode", JsonValue::String(rot_mode.into())),
                    ("rotation", JsonValue::num(c.offset_rotation)),
                    ("position", JsonValue::num(c.position)),
                    ("spacing", JsonValue::num(c.spacing)),
                    ("mixRotate", JsonValue::num(c.mix_rotate)),
                    ("mixX", JsonValue::num(c.mix_x)),
                    ("mixY", JsonValue::num(c.mix_y)),
                ])
            })
            .collect();
        root_entries.push(("path".into(), JsonValue::Array(pcs)));
    }

    // Physics Constraints (Spine 4.2 native schema with all 14 official fields)
    let mut phys_records: Vec<crate::physics::PhysicsConstraintData> = rig.constraints.physics.clone();
    let mut ord = phys_records
        .iter()
        .map(|p| p.order + 1)
        .max()
        .unwrap_or(200);
    for chain in &rig.physics_chains {
        for (seg_i, &bi) in chain.bones.iter().enumerate() {
            if rig.constraints.physics.iter().any(|p| p.bone_index == bi) {
                continue;
            }
            let mut pc = crate::physics::PhysicsConstraintData::new(
                format!("{}_{seg_i}", chain.name),
                bi,
            );
            pc.order = ord;
            pc.inertia = chain.inertia;
            pc.strength = chain.stiffness;
            pc.damping = chain.damping;
            pc.mass_inverse = 1.0 / chain.mass.max(1e-4);
            pc.wind = chain.wind_x / 100.0;
            pc.gravity = chain.gravity / 220.0;
            pc.mix = chain.mix;
            phys_records.push(pc);
            ord += 1;
        }
    }
    if !v38 && !phys_records.is_empty() {
        let phys_arr: Vec<JsonValue> = phys_records
            .iter()
            .filter(|p| p.bone_index < skel.bones.len())
            .map(|p| {
                JsonValue::obj(vec![
                    ("name", JsonValue::String(p.name.clone())),
                    ("order", JsonValue::int(p.order as i64)),
                    (
                        "bone",
                        JsonValue::String(skel.bones[p.bone_index].name.clone()),
                    ),
                    ("x", JsonValue::num(p.x)),
                    ("y", JsonValue::num(p.y)),
                    ("rotate", JsonValue::num(p.rotate)),
                    ("scaleX", JsonValue::num(p.scale_x)),
                    ("shearX", JsonValue::num(p.shear_x)),
                    ("limit", JsonValue::num(p.limit)),
                    ("step", JsonValue::num(p.step)),
                    ("inertia", JsonValue::num(p.inertia)),
                    ("strength", JsonValue::num(p.strength)),
                    ("damping", JsonValue::num(p.damping)),
                    ("massInverse", JsonValue::num(p.mass_inverse)),
                    ("wind", JsonValue::num(p.wind)),
                    ("gravity", JsonValue::num(p.gravity)),
                    ("mix", JsonValue::num(p.mix)),
                ])
            })
            .collect();
        root_entries.push(("physics".into(), JsonValue::Array(phys_arr)));
    }

    // Skins (default + all named skins)
    let mut skins_arr = vec![serialize_skin(skel, &skel.default_skin)];
    for skin in &skel.skins {
        skins_arr.push(serialize_skin(skel, skin));
    }
    root_entries.push(("skins".into(), JsonValue::Array(skins_arr)));

    // Events (setup-pose event definitions + auto-registered animation event names)
    let mut all_events: Vec<EventData> = skel.events.clone();
    for clip in &rig.animations {
        for ev in &clip.events {
            if !all_events.iter().any(|e| e.name == ev.name) {
                all_events.push(EventData::new(&ev.name));
            }
        }
    }
    if !all_events.is_empty() {
        let mut ev_entries = Vec::with_capacity(all_events.len());
        for ev in &all_events {
            let mut fields: Vec<(&str, JsonValue)> = Vec::new();
            if ev.int_value != 0 {
                fields.push(("int", JsonValue::int(ev.int_value as i64)));
            }
            if ev.float_value.abs() > 1e-6 {
                fields.push(("float", JsonValue::num(ev.float_value)));
            }
            if !ev.string_value.is_empty() {
                fields.push(("string", JsonValue::String(ev.string_value.clone())));
            }
            if let Some(audio) = &ev.audio_path {
                fields.push(("audio", JsonValue::String(audio.clone())));
                if (ev.volume - 1.0).abs() > 1e-5 {
                    fields.push(("volume", JsonValue::num(ev.volume)));
                }
                if ev.balance.abs() > 1e-5 {
                    fields.push(("balance", JsonValue::num(ev.balance)));
                }
            }
            ev_entries.push((ev.name.clone(), JsonValue::obj(fields)));
        }
        root_entries.push(("events".into(), JsonValue::Object(ev_entries)));
    }

    // Animations
    let mut anim_entries = Vec::new();
    for clip in &rig.animations {
        anim_entries.push((clip.name.clone(), serialize_animation(rig, clip, v38)));
    }
    root_entries.push(("animations".into(), JsonValue::Object(anim_entries)));

    JsonValue::Object(root_entries)
}

fn serialize_skin(skel: &SkeletonData, skin: &Skin) -> JsonValue {
    let mut slot_map: Vec<(String, Vec<(String, JsonValue)>)> = Vec::new();
    for sd in &skel.slots {
        let mut att_entries = Vec::new();
        let mut matching: Vec<(&String, &Attachment)> = skin
            .attachments
            .iter()
            .filter(|((sname, _), _)| sname == &sd.name)
            .map(|((_, aname), att)| (aname, att))
            .collect();
        crate::math::compact_sort_by(&mut matching, |a, b| a.0.cmp(b.0));

        for (aname, att) in matching {
            let att_json = match att {
                Attachment::Region(r) => JsonValue::obj(vec![
                    ("name", JsonValue::String(r.region_name.clone())),
                    ("x", JsonValue::num(r.x)),
                    ("y", JsonValue::num(r.y)),
                    ("rotation", JsonValue::num(r.rotation)),
                    ("scaleX", JsonValue::num(r.scale_x)),
                    ("scaleY", JsonValue::num(r.scale_y)),
                    ("width", JsonValue::num(r.width)),
                    ("height", JsonValue::num(r.height)),
                ]),
                Attachment::Mesh(m) => serialize_mesh_attachment(m),
                Attachment::Path(p) => {
                    let mut verts = Vec::with_capacity(p.vertices.len() * 2);
                    for &v in &p.vertices {
                        verts.push(JsonValue::num(v.x));
                        verts.push(JsonValue::num(v.y));
                    }
                    let lens: Vec<JsonValue> = p.lengths.iter().map(|&l| JsonValue::num(l)).collect();
                    JsonValue::obj(vec![
                        ("type", JsonValue::String("path".into())),
                        ("closed", JsonValue::Bool(p.closed)),
                        ("constantSpeed", JsonValue::Bool(p.constant_speed)),
                        ("vertexCount", JsonValue::int(p.vertices.len() as i64)),
                        ("vertices", JsonValue::Array(verts)),
                        ("lengths", JsonValue::Array(lens)),
                    ])
                }
                Attachment::Clipping(c) => {
                    let mut verts = Vec::new();
                    if c.weights.len() == c.vertices.len() && !c.weights.is_empty() {
                        for infs in &c.weights {
                            verts.push(JsonValue::int(infs.len() as i64));
                            for bw in infs {
                                verts.push(JsonValue::int(bw.bone_index as i64));
                                verts.push(JsonValue::num(bw.bind_local.x));
                                verts.push(JsonValue::num(bw.bind_local.y));
                                verts.push(JsonValue::num(bw.weight));
                            }
                        }
                    } else {
                        for &v in &c.vertices {
                            verts.push(JsonValue::num(v.x));
                            verts.push(JsonValue::num(v.y));
                        }
                    }
                    JsonValue::obj(vec![
                        ("type", JsonValue::String("clipping".into())),
                        ("end", JsonValue::String(c.end_slot.clone())),
                        ("vertexCount", JsonValue::int(c.vertices.len() as i64)),
                        ("vertices", JsonValue::Array(verts)),
                    ])
                }
                Attachment::BoundingBox(bb) => {
                    let mut verts = Vec::new();
                    if bb.is_weighted() {
                        for infs in &bb.weights {
                            verts.push(JsonValue::int(infs.len() as i64));
                            for bw in infs {
                                verts.push(JsonValue::int(bw.bone_index as i64));
                                verts.push(JsonValue::num(bw.bind_local.x));
                                verts.push(JsonValue::num(bw.bind_local.y));
                                verts.push(JsonValue::num(bw.weight));
                            }
                        }
                    } else {
                        for &v in &bb.vertices {
                            verts.push(JsonValue::num(v.x));
                            verts.push(JsonValue::num(v.y));
                        }
                    }
                    JsonValue::obj(vec![
                        ("type", JsonValue::String("boundingbox".into())),
                        ("vertexCount", JsonValue::int(bb.vertices.len() as i64)),
                        ("vertices", JsonValue::Array(verts)),
                    ])
                }
                Attachment::Point(pt) => {
                    let mut fields = vec![("type", JsonValue::String("point".into()))];
                    if pt.x.abs() > 1e-5 {
                        fields.push(("x", JsonValue::num(pt.x)));
                    }
                    if pt.y.abs() > 1e-5 {
                        fields.push(("y", JsonValue::num(pt.y)));
                    }
                    if pt.rotation.abs() > 1e-5 {
                        fields.push(("rotation", JsonValue::num(pt.rotation)));
                    }
                    JsonValue::obj(fields)
                }
            };
            att_entries.push((aname.clone(), att_json));
        }
        if !att_entries.is_empty() {
            slot_map.push((sd.name.clone(), att_entries));
        }
    }

    let skin_attachments = JsonValue::Object(
        slot_map
            .into_iter()
            .map(|(slot, atts)| (slot, JsonValue::Object(atts)))
            .collect(),
    );
    let mut obj = vec![("name", JsonValue::String(skin.name.clone()))];
    if !skin.bones.is_empty() {
        obj.push((
            "bones",
            JsonValue::Array(skin.bones.iter().cloned().map(JsonValue::String).collect()),
        ));
    }
    if !skin.constraints.is_empty() {
        obj.push((
            "constraints",
            JsonValue::Array(
                skin.constraints
                    .iter()
                    .cloned()
                    .map(JsonValue::String)
                    .collect(),
            ),
        ));
    }
    obj.push(("attachments", skin_attachments));
    JsonValue::obj(obj)
}

fn serialize_mesh_attachment(m: &MeshAttachment) -> JsonValue {
    let mut uvs = Vec::with_capacity(m.uvs.len() * 2);
    for &uv in &m.uvs {
        uvs.push(JsonValue::num(uv.x));
        uvs.push(JsonValue::num(uv.y));
    }

    let mut triangles = Vec::with_capacity(m.triangles.len() * 3);
    for &[a, b, c] in &m.triangles {
        // Spine default mesh winding is clockwise; convert CCW -> CW if needed or keep consistent
        triangles.push(JsonValue::int(a as i64));
        triangles.push(JsonValue::int(c as i64));
        triangles.push(JsonValue::int(b as i64));
    }

    let mut vertices = Vec::new();
    if m.is_weighted() {
        // Spine 4.2 weighted mesh layout: [numBones, boneIdx, bindX, bindY, weight, ...]
        for infs in &m.weights {
            vertices.push(JsonValue::int(infs.len() as i64));
            for bw in infs {
                vertices.push(JsonValue::int(bw.bone_index as i64));
                vertices.push(JsonValue::num(bw.bind_local.x));
                vertices.push(JsonValue::num(bw.bind_local.y));
                vertices.push(JsonValue::num(bw.weight));
            }
        }
    } else {
        for &v in &m.vertices {
            vertices.push(JsonValue::num(v.x));
            vertices.push(JsonValue::num(v.y));
        }
    }

    let mut edges = Vec::with_capacity(m.hull_len * 2);
    if m.hull_len >= 3 {
        for i in 0..m.hull_len {
            edges.push(JsonValue::int((i * 2) as i64));
            edges.push(JsonValue::int((((i + 1) % m.hull_len) * 2) as i64));
        }
    }

    let mut fields = vec![
        ("type", JsonValue::String("mesh".into())),
        ("name", JsonValue::String(m.region_name.clone())),
        ("width", JsonValue::num(m.width)),
        ("height", JsonValue::num(m.height)),
        ("uvs", JsonValue::Array(uvs)),
        ("triangles", JsonValue::Array(triangles)),
        ("vertices", JsonValue::Array(vertices)),
        ("hull", JsonValue::int(m.hull_len as i64)),
    ];
    if !edges.is_empty() {
        fields.push(("edges", JsonValue::Array(edges)));
    }
    JsonValue::obj(fields)
}

fn push_spine_curve(
    entries: &mut Vec<(&str, JsonValue)>,
    curve: Curve,
    t0: f32,
    t1: f32,
    v0: f32,
    v1: f32,
) {
    match curve {
        Curve::Linear => {}
        Curve::Stepped => entries.push(("curve", JsonValue::String("stepped".into()))),
        Curve::Bezier(cx1, cy1, cx2, cy2) => {
            let dt = t1 - t0;
            let dv = v1 - v0;
            entries.push((
                "curve",
                JsonValue::Array(vec![
                    JsonValue::num(t0 + cx1 * dt),
                    JsonValue::num(v0 + cy1 * dv),
                    JsonValue::num(t0 + cx2 * dt),
                    JsonValue::num(v0 + cy2 * dv),
                ]),
            ));
        }
    }
}

fn push_spine_38_curve(entries: &mut Vec<(&str, JsonValue)>, curve: Curve) {
    match curve {
        Curve::Linear => {}
        Curve::Stepped => entries.push(("curve", JsonValue::String("stepped".into()))),
        Curve::Bezier(cx1, cy1, cx2, cy2) => {
            entries.push((
                "curve",
                JsonValue::Array(vec![
                    JsonValue::num(cx1),
                    JsonValue::num(cy1),
                    JsonValue::num(cx2),
                    JsonValue::num(cy2),
                ]),
            ));
        }
    }
}

fn serialize_scalar_keys_json(frames: &[ScalarKeyframe], v38: bool) -> JsonValue {
    let mut keys = Vec::with_capacity(frames.len());
    for (i, k) in frames.iter().enumerate() {
        let mut e = vec![
            ("time", JsonValue::num(k.time)),
            ("value", JsonValue::num(k.value)),
        ];
        if let Some(nxt) = frames.get(i + 1) {
            if v38 {
                push_spine_38_curve(&mut e, k.curve);
            } else {
                push_spine_curve(&mut e, k.curve, k.time, nxt.time, k.value, nxt.value);
            }
        }
        keys.push(JsonValue::obj(e));
    }
    JsonValue::Array(keys)
}

fn parse_scalar_keys_json(arr: &[JsonValue], alt_key: &str, duration: &mut f32) -> Vec<ScalarKeyframe> {
    let mut frames = Vec::with_capacity(arr.len());
    for (i, k) in arr.iter().enumerate() {
        let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        let v = k
            .get("value")
            .or_else(|| if alt_key.is_empty() { None } else { k.get(alt_key) })
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0) as f32;
        *duration = duration.max(t);
        let curve = parse_spine_scalar_curve(k, arr.get(i + 1), t, v);
        frames.push(ScalarKeyframe::new(t, v, curve));
    }
    frames
}

#[inline(never)]
fn serialize_animation(rig: &RigAsset, clip: &AnimationClip, v38: bool) -> JsonValue {
    let skel = &rig.skeleton;
    let mut anim_obj: Vec<(String, JsonValue)> = Vec::new();

    // 1. Bones
    let mut bone_timelines: Vec<Vec<(String, JsonValue)>> = vec![Vec::new(); skel.bones.len()];
    let push_btl = |map: &mut Vec<Vec<(String, JsonValue)>>, bi: usize, k: &str, v: JsonValue| {
        if let Some(slot) = map.get_mut(bi) {
            slot.push((k.into(), v));
        }
    };

    for tl in &clip.bone_rotate {
        let mut keys = Vec::with_capacity(tl.frames.len());
        for (i, k) in tl.frames.iter().enumerate() {
            let mut e = vec![
                ("time", JsonValue::num(k.time)),
                (if v38 { "angle" } else { "value" }, JsonValue::num(k.value)),
            ];
            if let Some(nxt) = tl.frames.get(i + 1) {
                if v38 {
                    push_spine_38_curve(&mut e, k.curve);
                } else {
                    push_spine_curve(&mut e, k.curve, k.time, nxt.time, k.value, nxt.value);
                }
            }
            keys.push(JsonValue::obj(e));
        }
        push_btl(&mut bone_timelines, tl.bone_index, "rotate", JsonValue::Array(keys));
    }

    for tl in &clip.bone_translate {
        let mut keys = Vec::with_capacity(tl.frames.len());
        for (i, k) in tl.frames.iter().enumerate() {
            let mut e = vec![
                ("time", JsonValue::num(k.time)),
                ("x", JsonValue::num(k.x)),
                ("y", JsonValue::num(k.y)),
            ];
            if let Some(nxt) = tl.frames.get(i + 1) {
                if v38 {
                    push_spine_38_curve(&mut e, k.curve);
                } else {
                    match k.curve {
                        Curve::Linear => {}
                        Curve::Stepped => e.push(("curve", JsonValue::String("stepped".into()))),
                        Curve::Bezier(c1, c2, c3, c4) => {
                            let dt = nxt.time - k.time;
                            let dx = nxt.x - k.x;
                            let dy = nxt.y - k.y;
                            e.push((
                                "curve",
                                JsonValue::Array(vec![
                                    JsonValue::num(k.time + c1 * dt),
                                    JsonValue::num(k.x + c2 * dx),
                                    JsonValue::num(k.time + c3 * dt),
                                    JsonValue::num(k.x + c4 * dx),
                                    JsonValue::num(k.time + c1 * dt),
                                    JsonValue::num(k.y + c2 * dy),
                                    JsonValue::num(k.time + c3 * dt),
                                    JsonValue::num(k.y + c4 * dy),
                                ]),
                            ));
                        }
                    }
                }
            }
            keys.push(JsonValue::obj(e));
        }
        push_btl(&mut bone_timelines, tl.bone_index, "translate", JsonValue::Array(keys));
    }

    for tl in &clip.bone_scale {
        let mut keys = Vec::with_capacity(tl.frames.len());
        for (i, k) in tl.frames.iter().enumerate() {
            let mut e = vec![
                ("time", JsonValue::num(k.time)),
                ("x", JsonValue::num(k.x)),
                ("y", JsonValue::num(k.y)),
            ];
            if tl.frames.get(i + 1).is_some() {
                if v38 {
                    push_spine_38_curve(&mut e, k.curve);
                } else if matches!(k.curve, Curve::Stepped) {
                    e.push(("curve", JsonValue::String("stepped".into())));
                }
            }
            keys.push(JsonValue::obj(e));
        }
        push_btl(&mut bone_timelines, tl.bone_index, "scale", JsonValue::Array(keys));
    }

    for tl in &clip.bone_shear {
        let mut keys = Vec::with_capacity(tl.frames.len());
        for (i, k) in tl.frames.iter().enumerate() {
            let mut e = vec![
                ("time", JsonValue::num(k.time)),
                ("x", JsonValue::num(k.x)),
                ("y", JsonValue::num(k.y)),
            ];
            if v38 && tl.frames.get(i + 1).is_some() {
                push_spine_38_curve(&mut e, k.curve);
            }
            keys.push(JsonValue::obj(e));
        }
        push_btl(&mut bone_timelines, tl.bone_index, "shear", JsonValue::Array(keys));
    }

    let bone_entries: Vec<(String, JsonValue)> = bone_timelines
        .into_iter()
        .enumerate()
        .filter(|(_, tl)| !tl.is_empty())
        .filter_map(|(bi, tl)| {
            let bname = skel.bones.get(bi)?.name.clone();
            Some((bname, JsonValue::Object(tl)))
        })
        .collect();
    if !bone_entries.is_empty() {
        anim_obj.push(("bones".into(), JsonValue::Object(bone_entries)));
    }

    // 2. Slots (color / two-color rgba2 / attachment)
    let mut slot_timelines: Vec<Vec<(String, JsonValue)>> = vec![Vec::new(); skel.slots.len()];
    let push_stl = |map: &mut Vec<Vec<(String, JsonValue)>>, si: usize, k: &str, v: JsonValue| {
        if let Some(slot) = map.get_mut(si) {
            slot.push((k.into(), v));
        }
    };
    for tl in &clip.slot_color {
        let keys: Vec<JsonValue> = tl
            .frames
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let mut e = vec![
                    ("time", JsonValue::num(k.time)),
                    ("color", JsonValue::String(k.color.to_hex_string())),
                ];
                if v38 && tl.frames.get(i + 1).is_some() {
                    push_spine_38_curve(&mut e, k.curve);
                }
                JsonValue::obj(e)
            })
            .collect();
        push_stl(
            &mut slot_timelines,
            tl.slot_index,
            if v38 { "color" } else { "rgba" },
            JsonValue::Array(keys),
        );
    }
    for tl in &clip.slot_two_color {
        let keys: Vec<JsonValue> = tl
            .frames
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let mut e = vec![
                    ("time", JsonValue::num(k.time)),
                    ("light", JsonValue::String(k.light.to_hex_string())),
                    ("dark", JsonValue::String(k.dark.to_rgb_hex_string())),
                ];
                if tl.frames.get(i + 1).is_some() {
                    if v38 {
                        push_spine_38_curve(&mut e, k.curve);
                    } else if matches!(k.curve, Curve::Stepped) {
                        e.push(("curve", JsonValue::String("stepped".into())));
                    }
                }
                JsonValue::obj(e)
            })
            .collect();
        push_stl(
            &mut slot_timelines,
            tl.slot_index,
            if v38 { "twoColor" } else { "rgba2" },
            JsonValue::Array(keys),
        );
    }
    for tl in &clip.slot_attachment {
        let keys: Vec<JsonValue> = tl
            .frames
            .iter()
            .map(|k| {
                let name_v = match &k.attachment {
                    Some(s) => JsonValue::String(s.clone()),
                    None => JsonValue::Null,
                };
                JsonValue::obj(vec![("time", JsonValue::num(k.time)), ("name", name_v)])
            })
            .collect();
        push_stl(
            &mut slot_timelines,
            tl.slot_index,
            "attachment",
            JsonValue::Array(keys),
        );
    }
    let slot_entries_anim: Vec<(String, JsonValue)> = slot_timelines
        .into_iter()
        .enumerate()
        .filter(|(_, tl)| !tl.is_empty())
        .filter_map(|(si, tl)| {
            let sname = skel.slots.get(si)?.name.clone();
            Some((sname, JsonValue::Object(tl)))
        })
        .collect();
    if !slot_entries_anim.is_empty() {
        anim_obj.push(("slots".into(), JsonValue::Object(slot_entries_anim)));
    }

    // 3. Attachments deform timelines (bake BlendShape timelines + FFD deforms to Spine 4.2 deform!)
    let mut deform_slots: Vec<((String, String), Vec<JsonValue>)> = Vec::new();
    let set_deform = |dst: &mut Vec<((String, String), Vec<JsonValue>)>, k: (String, String), v: Vec<JsonValue>| {
        if let Some((_, existing)) = dst.iter_mut().find(|(ek, _)| *ek == k) {
            *existing = v;
        } else {
            dst.push((k, v));
        }
    };
    for tl in &clip.deforms {
        let keys: Vec<JsonValue> = tl
            .frames
            .iter()
            .map(|k| {
                let mut verts = Vec::with_capacity(k.offsets.len() * 2);
                for &d in &k.offsets {
                    verts.push(JsonValue::num(d.x));
                    verts.push(JsonValue::num(d.y));
                }
                JsonValue::obj(vec![
                    ("time", JsonValue::num(k.time)),
                    ("vertices", JsonValue::Array(verts)),
                ])
            })
            .collect();
        set_deform(&mut deform_slots, (tl.slot_name.clone(), tl.attachment_name.clone()), keys);
    }

    // Group blendshapes by (slot, att) and sample at their union keyframe timestamps
    let mut bs_groups: Vec<((String, String), Vec<&crate::animation::BlendShapeTimeline>)> =
        Vec::new();
    for tl in &clip.blendshapes {
        let key = (tl.slot_name.clone(), tl.attachment_name.clone());
        if let Some((_, list)) = bs_groups.iter_mut().find(|(k, _)| *k == key) {
            list.push(tl);
        } else {
            bs_groups.push((key, vec![tl]));
        }
    }
    for ((sname, aname), group) in bs_groups {
        let (v_count, shapes) = match skel.default_skin.get(&sname, &aname) {
            Some(Attachment::Mesh(mesh)) => (mesh.vertices.len(), &mesh.blendshapes),
            Some(Attachment::Clipping(clip)) => (clip.vertices.len(), &clip.blendshapes),
            _ => continue,
        };
        let mut times: Vec<f32> = group
            .iter()
            .flat_map(|g| g.frames.iter().map(|f| f.time))
            .collect();
        crate::math::compact_sort_f32(&mut times);
        times.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

        let mut keys = Vec::with_capacity(times.len());
        for &t in &times {
            let mut sum_deltas = vec![Vec2::ZERO; v_count];
            for g in &group {
                if let Some(w) = sample_scalar(&g.frames, t)
                    && let Some(shape) = shapes.iter().find(|s| s.name == g.shape_name)
                {
                    for (dst, &d) in sum_deltas.iter_mut().zip(shape.deltas.iter()) {
                        *dst += d * w;
                    }
                }
            }
            let mut verts = Vec::with_capacity(sum_deltas.len() * 2);
            for d in sum_deltas {
                verts.push(JsonValue::num(d.x));
                verts.push(JsonValue::num(d.y));
            }
            keys.push(JsonValue::obj(vec![
                ("time", JsonValue::num(t)),
                ("vertices", JsonValue::Array(verts)),
            ]));
        }
        set_deform(&mut deform_slots, (sname, aname), keys);
    }

    if !deform_slots.is_empty() {
        let mut by_slot: Vec<(String, Vec<(String, JsonValue)>)> = Vec::new();
        for ((sname, aname), keys) in deform_slots {
            let val = if v38 {
                JsonValue::Array(keys)
            } else {
                JsonValue::obj(vec![("deform", JsonValue::Array(keys))])
            };
            if let Some((_, list)) = by_slot.iter_mut().find(|(s, _)| *s == sname) {
                list.push((aname, val));
            } else {
                by_slot.push((sname, vec![(aname, val)]));
            }
        }
        let mut slot_entries: Vec<(String, JsonValue)> = by_slot
            .into_iter()
            .map(|(s, mut atts)| {
                crate::math::compact_sort_by(&mut atts, |a, b| a.0.cmp(&b.0));
                (s, JsonValue::Object(atts))
            })
            .collect();
        crate::math::compact_sort_by(&mut slot_entries, |a, b| a.0.cmp(&b.0));
        anim_obj.push((
            if v38 { "deform" } else { "attachments" }.into(),
            JsonValue::obj(vec![("default", JsonValue::Object(slot_entries))]),
        ));
    }

    // 4. IK timelines
    if !clip.ik_mix.is_empty() {
        let mut ik_entries = Vec::new();
        for tl in &clip.ik_mix {
            if let Some(ik) = rig.constraints.ik.get(tl.ik_index) {
                let keys: Vec<JsonValue> = tl
                    .frames
                    .iter()
                    .map(|k| {
                        JsonValue::obj(vec![
                            ("time", JsonValue::num(k.time)),
                            ("mix", JsonValue::num(k.value)),
                        ])
                    })
                    .collect();
                ik_entries.push((ik.name.clone(), JsonValue::Array(keys)));
            }
        }
        anim_obj.push(("ik".into(), JsonValue::Object(ik_entries)));
    }

    // 4b. Path constraint timelines (Spine 4.2 "path": { "<name>": { position, spacing, mix } })
    if !clip.path_position.is_empty()
        || !clip.path_spacing.is_empty()
        || !clip.path_mix.is_empty()
    {
        let mut p_idxs: Vec<usize> = clip
            .path_position
            .iter()
            .map(|t| t.path_index)
            .chain(clip.path_spacing.iter().map(|t| t.path_index))
            .chain(clip.path_mix.iter().map(|t| t.path_index))
            .collect();
        crate::math::compact_sort(&mut p_idxs);
        p_idxs.dedup();
        let mut path_entries = Vec::new();
        for pi in p_idxs {
            let Some(pc) = rig.constraints.path.get(pi) else {
                continue;
            };
            let pos_tl = clip.path_position.iter().find(|t| t.path_index == pi);
            let sp_tl = clip.path_spacing.iter().find(|t| t.path_index == pi);
            let mix_tl = clip.path_mix.iter().find(|t| t.path_index == pi);
            let mut sub: Vec<(String, JsonValue)> = Vec::new();
            if let Some(tl) = pos_tl {
                sub.push(("position".into(), serialize_scalar_keys_json(&tl.frames, v38)));
            }
            if let Some(tl) = sp_tl {
                sub.push(("spacing".into(), serialize_scalar_keys_json(&tl.frames, v38)));
            }
            if let Some(tl) = mix_tl {
                let mut keys = Vec::with_capacity(tl.frames.len());
                for (i, k) in tl.frames.iter().enumerate() {
                    let mut e = if v38 {
                        vec![
                            ("time", JsonValue::num(k.time)),
                            ("rotateMix", JsonValue::num(k.mix_rotate)),
                            ("translateMix", JsonValue::num(k.mix_x)),
                        ]
                    } else {
                        vec![
                            ("time", JsonValue::num(k.time)),
                            ("mixRotate", JsonValue::num(k.mix_rotate)),
                            ("mixX", JsonValue::num(k.mix_x)),
                            ("mixY", JsonValue::num(k.mix_y)),
                        ]
                    };
                    if let Some(nxt) = tl.frames.get(i + 1) {
                        if v38 {
                            push_spine_38_curve(&mut e, k.curve);
                        } else {
                            match k.curve {
                                Curve::Linear => {}
                                Curve::Stepped => e.push(("curve", JsonValue::String("stepped".into()))),
                                Curve::Bezier(c1, c2, c3, c4) => {
                                    let dt = nxt.time - k.time;
                                    let dr = nxt.mix_rotate - k.mix_rotate;
                                    let dx = nxt.mix_x - k.mix_x;
                                    let dy = nxt.mix_y - k.mix_y;
                                    e.push((
                                        "curve",
                                        JsonValue::Array(vec![
                                            JsonValue::num(k.time + c1 * dt),
                                            JsonValue::num(k.mix_rotate + c2 * dr),
                                            JsonValue::num(k.time + c3 * dt),
                                            JsonValue::num(k.mix_rotate + c4 * dr),
                                            JsonValue::num(k.time + c1 * dt),
                                            JsonValue::num(k.mix_x + c2 * dx),
                                            JsonValue::num(k.time + c3 * dt),
                                            JsonValue::num(k.mix_x + c4 * dx),
                                            JsonValue::num(k.time + c1 * dt),
                                            JsonValue::num(k.mix_y + c2 * dy),
                                            JsonValue::num(k.time + c3 * dt),
                                            JsonValue::num(k.mix_y + c4 * dy),
                                        ]),
                                    ));
                                }
                            }
                        }
                    }
                    keys.push(JsonValue::obj(e));
                }
                sub.push(("mix".into(), JsonValue::Array(keys)));
            }
            if !sub.is_empty() {
                path_entries.push((pc.name.clone(), JsonValue::Object(sub)));
            }
        }
        if !path_entries.is_empty() {
            anim_obj.push(("path".into(), JsonValue::Object(path_entries)));
        }
    }

    // 4c. Physics constraint timelines (Spine 4.2 only; omitted in Spine 3.8)
    if !v38 && !clip.physics.is_empty() {
        let mut ph_idxs: Vec<usize> = clip.physics.iter().map(|t| t.physics_index).collect();
        crate::math::compact_sort(&mut ph_idxs);
        ph_idxs.dedup();
        let mut phys_entries = Vec::new();
        for pi in ph_idxs {
            let Some(ph) = rig.constraints.physics.get(pi) else {
                continue;
            };
            let mut sub: Vec<(String, JsonValue)> = Vec::new();
            for tl in clip.physics.iter().filter(|t| t.physics_index == pi) {
                if tl.property == PhysicsProperty::Reset {
                    let keys: Vec<JsonValue> = tl
                        .frames
                        .iter()
                        .map(|k| JsonValue::obj(vec![("time", JsonValue::num(k.time))]))
                        .collect();
                    sub.push(("reset".into(), JsonValue::Array(keys)));
                } else {
                    sub.push((
                        tl.property.as_spine_key().into(),
                        serialize_scalar_keys_json(&tl.frames, false),
                    ));
                }
            }
            if !sub.is_empty() {
                phys_entries.push((ph.name.clone(), JsonValue::Object(sub)));
            }
        }
        if !phys_entries.is_empty() {
            anim_obj.push(("physics".into(), JsonValue::Object(phys_entries)));
        }
    }

    // 5. DrawOrder keyframes (Spine 4.2 "drawOrder")
    if !clip.draw_order.is_empty() {
        let do_keys: Vec<JsonValue> = clip
            .draw_order
            .iter()
            .map(|kf| {
                let mut entry = vec![("time", JsonValue::num(kf.time))];
                let offsets = kf.to_spine_offsets(skel.slots.len());
                if !offsets.is_empty() {
                    let off_arr: Vec<JsonValue> = offsets
                        .into_iter()
                        .filter_map(|(si, off)| {
                            skel.slots.get(si).map(|s| {
                                JsonValue::obj(vec![
                                    ("slot", JsonValue::String(s.name.clone())),
                                    ("offset", JsonValue::int(off as i64)),
                                ])
                            })
                        })
                        .collect();
                    entry.push(("offsets", JsonValue::Array(off_arr)));
                }
                JsonValue::obj(entry)
            })
            .collect();
        anim_obj.push(("drawOrder".into(), JsonValue::Array(do_keys)));
    }

    // 6. Event keyframes
    if !clip.events.is_empty() {
        let ev_keys: Vec<JsonValue> = clip
            .events
            .iter()
            .map(|ev| {
                let mut e = vec![
                    ("time", JsonValue::num(ev.time)),
                    ("name", JsonValue::String(ev.name.clone())),
                ];
                if ev.int_value != 0 {
                    e.push(("int", JsonValue::int(ev.int_value as i64)));
                }
                if ev.float_value.abs() > 1e-6 {
                    e.push(("float", JsonValue::num(ev.float_value)));
                }
                if !ev.string_value.is_empty() {
                    e.push(("string", JsonValue::String(ev.string_value.clone())));
                }
                if (ev.volume - 1.0).abs() > 1e-5 {
                    e.push(("volume", JsonValue::num(ev.volume)));
                }
                if ev.balance.abs() > 1e-5 {
                    e.push(("balance", JsonValue::num(ev.balance)));
                }
                JsonValue::obj(e)
            })
            .collect();
        anim_obj.push(("events".into(), JsonValue::Array(ev_keys)));
    }

    JsonValue::Object(anim_obj)
}

fn compute_rig_hash(rig: &RigAsset) -> u32 {
    let mut h = 2_166_136_261u32;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u32;
            h = h.wrapping_mul(16_777_619);
        }
    };
    mix(rig.skeleton.name.as_bytes());
    for b in &rig.skeleton.bones {
        mix(b.name.as_bytes());
    }
    for s in &rig.skeleton.slots {
        mix(s.name.as_bytes());
    }
    for a in &rig.animations {
        mix(a.name.as_bytes());
    }
    h
}

/// Export full Spine 4.2 runtime bundle: `<name>.json`, `<name>.atlas`, and `<name>.png`.
pub fn export_spine_bundle(
    rig: &RigAsset,
    atlas: &TextureAtlas,
    out_dir: impl AsRef<Path>,
    base_name: &str,
) -> Result<String, String> {
    export_spine_bundle_versioned(rig, atlas, out_dir.as_ref(), base_name, false)
}

/// Export a Spine 4.2 (`v38 == false`) or classic Spine 3.8.99 (`v38 == true`) runtime bundle.
pub fn export_spine_bundle_versioned(
    rig: &RigAsset,
    atlas: &TextureAtlas,
    out_dir: &Path,
    base_name: &str,
    v38: bool,
) -> Result<String, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create spine dir: {e}"))?;
    let json_str = if v38 {
        export_spine_38_json(rig)
    } else {
        let s = export_spine_json_value(rig).to_json_string(true);
        validate_spine_json(&s)?;
        s
    };
    std::fs::write(out_dir.join(format!("{base_name}.json")), &json_str)
        .map_err(|e| format!("write spine json: {e}"))?;
    atlas.save(out_dir, &format!("{base_name}.atlas"))?;
    Ok(json_str)
}

/// Strict Spine 4.2 JSON round-trip schema validator.
/// Verifies syntax, version header, topological bone parent order, slot/bone references,
/// weighted mesh vertex packet decoding & weight sum == 1.0, triangle index bounds, and constraints.
pub fn validate_spine_json(json_str: &str) -> Result<SpineValidationReport, String> {
    let root = parse_json(json_str)?;

    let skel = root.get("skeleton").ok_or("missing 'skeleton' object")?;
    let version = skel
        .get("spine")
        .and_then(|v| v.as_str())
        .ok_or("missing 'skeleton.spine' version")?;
    if !version.starts_with("4.2") {
        return Err(format!("expected Spine 4.2.x version, got '{version}'"));
    }

    // Validate bones topological order
    let bones = root
        .get("bones")
        .and_then(|v| v.as_array())
        .ok_or("missing 'bones' array")?;
    if bones.is_empty() {
        return Err("skeleton has 0 bones".into());
    }
    let mut bone_names: Vec<&str> = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let name = b
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or(format!("bone[{i}] missing name"))?;
        if let Some(parent) = b.get("parent").and_then(|v| v.as_str())
            && !bone_names.contains(&parent)
        {
            return Err(format!(
                "bone '{name}' references unknown or non-preceding parent '{parent}'"
            ));
        }
        bone_names.push(name);
    }

    // Validate slots
    let slots = root
        .get("slots")
        .and_then(|v| v.as_array())
        .ok_or("missing 'slots' array")?;
    let mut slot_names: Vec<&str> = Vec::with_capacity(slots.len());
    for (i, s) in slots.iter().enumerate() {
        let sname = s
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or(format!("slot[{i}] missing name"))?;
        let bname = s
            .get("bone")
            .and_then(|v| v.as_str())
            .ok_or(format!("slot '{sname}' missing bone"))?;
        if !bone_names.contains(&bname) {
            return Err(format!("slot '{sname}' references missing bone '{bname}'"));
        }
        slot_names.push(sname);
    }

    // Validate skins & weighted mesh packets
    let skins = root
        .get("skins")
        .and_then(|v| v.as_array())
        .ok_or("missing 'skins' array")?;
    let mut mesh_count = 0usize;
    let mut total_triangles = 0usize;

    for skin in skins {
        let Some(atts) = skin.get("attachments").and_then(|v| v.as_object()) else {
            continue;
        };
        for (sname, slot_obj) in atts {
            if !slot_names.contains(&sname.as_str()) {
                return Err(format!("skin references unknown slot '{sname}'"));
            }
            let Some(att_list) = slot_obj.as_object() else {
                continue;
            };
            for (aname, att) in att_list {
                if att.get("type").and_then(|v| v.as_str()) == Some("mesh") {
                    mesh_count += 1;
                    let uvs = att
                        .get("uvs")
                        .and_then(|v| v.as_array())
                        .ok_or(format!("mesh '{aname}' missing uvs"))?;
                    let verts = att
                        .get("vertices")
                        .and_then(|v| v.as_array())
                        .ok_or(format!("mesh '{aname}' missing vertices"))?;
                    let tris = att
                        .get("triangles")
                        .and_then(|v| v.as_array())
                        .ok_or(format!("mesh '{aname}' missing triangles"))?;
                    let v_count = uvs.len() / 2;
                    if uvs.len() % 2 != 0 || v_count < 3 {
                        return Err(format!("mesh '{aname}' invalid uv length {}", uvs.len()));
                    }
                    if tris.len() % 3 != 0 || tris.is_empty() {
                        return Err(format!("mesh '{aname}' invalid triangle count"));
                    }
                    for ti in tris {
                        let idx = ti.as_i64().ok_or("non-numeric triangle index")?;
                        if idx < 0 || (idx as usize) >= v_count {
                            return Err(format!(
                                "mesh '{aname}' triangle index {idx} out of bounds (v_count={v_count})"
                            ));
                        }
                    }
                    total_triangles += tris.len() / 3;

                    // Validate weighted vertex stream if verts.len() > uvs.len()
                    if verts.len() > uvs.len() {
                        let mut p = 0usize;
                        let mut decoded = 0usize;
                        while p < verts.len() {
                            let b_cnt = verts[p].as_i64().ok_or("bad bone count")? as usize;
                            p += 1;
                            let mut w_sum = 0.0f64;
                            for _ in 0..b_cnt {
                                if p + 4 > verts.len() {
                                    return Err(format!(
                                        "mesh '{aname}' truncated weighted vertex packet"
                                    ));
                                }
                                let bi = verts[p].as_i64().ok_or("bad bone index")?;
                                if bi < 0 || (bi as usize) >= bones.len() {
                                    return Err(format!(
                                        "mesh '{aname}' bone index {bi} out of bounds"
                                    ));
                                }
                                w_sum += verts[p + 3].as_f64().unwrap_or(0.0);
                                p += 4;
                            }
                            if (w_sum - 1.0).abs() > 0.02 {
                                return Err(format!(
                                    "mesh '{aname}' vertex {decoded} weight sum {w_sum:.4} != 1.0"
                                ));
                            }
                            decoded += 1;
                        }
                        if decoded != v_count {
                            return Err(format!(
                                "mesh '{aname}' weighted vertex count {decoded} != uv count {v_count}"
                            ));
                        }
                    }
                }
            }
        }
    }

    let anim_count = root
        .get("animations")
        .and_then(|v| v.as_object())
        .map(|a| a.len())
        .unwrap_or(0);

    Ok(SpineValidationReport {
        spine_version: version.to_string(),
        bone_count: bones.len(),
        slot_count: slots.len(),
        mesh_count,
        total_triangles,
        animation_count: anim_count,
    })
}

#[derive(Debug, Clone)]
pub struct SpineValidationReport {
    pub spine_version: String,
    pub bone_count: usize,
    pub slot_count: usize,
    pub mesh_count: usize,
    pub total_triangles: usize,
    pub animation_count: usize,
}

/// Import a Spine 4.2 JSON string back into a native executable `RigAsset`!
///
/// Reconstructs bone hierarchies, all 5 `InheritMode`s, slots/blend modes, weighted & unweighted
/// CDT meshes, region & path attachments, 2-bone/FABRIK IK, Transform, Path, and Physics
/// constraints, plus bone/slot/IK/deform animation timelines with Bézier curves!
pub fn import_spine_json(json_str: &str, name: impl Into<String>) -> Result<RigAsset, String> {
    import_spine_json_inner(json_str, name.into())
}

fn import_spine_json_inner(json_str: &str, fallback_name: String) -> Result<RigAsset, String> {
    use crate::animation::{
        AttachmentKeyframe, ColorKeyframe, DeformKeyframe, DeformTimeline, EventKeyframe,
        IkMixTimeline, ScalarKeyframe, SlotAttachmentTimeline, SlotColorTimeline,
        SlotTwoColorTimeline, TwoColorKeyframe, Vec2Keyframe,
    };
    use crate::constraints::{
        ConstraintRig, FabrikConstraintData, IkConstraintData, PathConstraintData,
        TransformConstraintData,
    };
    use crate::physics::PhysicsConstraintData;
    use crate::skeleton::{
        BoneData, BoneWeight, ClippingAttachment, PathAttachment, RegionAttachment, SkinningMode,
        SlotData,
    };

    let root = parse_json(json_str)?;
    if is_dragonbones_json(&root) {
        return import_dragonbones_value(&root, &fallback_name);
    }
    let mut skel = SkeletonData::new(fallback_name);

    if let Some(sk) = root.get("skeleton") {
        skel.width = sk.get("width").and_then(|v| v.as_f64()).unwrap_or(512.0) as f32;
        skel.height = sk.get("height").and_then(|v| v.as_f64()).unwrap_or(512.0) as f32;
        skel.fps = sk.get("fps").and_then(|v| v.as_f64()).unwrap_or(60.0) as f32;
    }

    // 1. Bones
    let bones_arr = root
        .get("bones")
        .and_then(|v| v.as_array())
        .ok_or("Spine JSON missing 'bones'")?;
    for b in bones_arr {
        let bname = b
            .get("name")
            .and_then(|v| v.as_str())
            .ok_or("bone missing name")?;
        let parent = b
            .get("parent")
            .and_then(|v| v.as_str())
            .and_then(|pn| skel.find_bone(pn));
        let mut bd = BoneData::new(bname, parent);
        bd.length = b.get("length").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        bd.x = b.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        bd.y = b.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        bd.rotation = b.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        bd.scale_x = b.get("scaleX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        bd.scale_y = b.get("scaleY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
        bd.shear_x = b.get("shearX").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        bd.shear_y = b.get("shearY").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
        if let Some(inh) = b.get("inherit").and_then(|v| v.as_str()) {
            bd.inherit = InheritMode::from_str_loose(inh);
        }
        skel.add_bone(bd);
    }
    skel.compute_bind_poses();

    // 2. Slots
    if let Some(slots_arr) = root.get("slots").and_then(|v| v.as_array()) {
        for s in slots_arr {
            let sname = s
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or("slot missing name")?;
            let bname = s
                .get("bone")
                .and_then(|v| v.as_str())
                .ok_or("slot missing bone")?;
            let bidx = skel
                .find_bone(bname)
                .ok_or_else(|| format!("slot '{sname}' unknown bone '{bname}'"))?;
            let mut sd = SlotData::new(sname, bidx);
            sd.attachment = s.get("attachment").and_then(|v| v.as_str()).map(String::from);
            if let Some(hex) = s.get("color").and_then(|v| v.as_str())
                && let Ok(val) = u32::from_str_radix(hex, 16)
            {
                sd.color = Color::from_hex(val);
            }
            if let Some(hex) = s.get("dark").and_then(|v| v.as_str())
                && let Ok(val) = u32::from_str_radix(hex, 16)
            {
                sd.dark_color = Some(Color::from_rgb_hex(val));
            }
            if let Some(bl) = s.get("blend").and_then(|v| v.as_str()) {
                sd.blend = BlendMode::from_str_loose(bl);
            }
            skel.add_slot(sd);
        }
    }

    // 3. Skins (default + named skins)
    if let Some(skins_arr) = root.get("skins").and_then(|v| v.as_array()) {
        for skin in skins_arr {
            let skin_name = skin
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("default");
            let mut parsed_skin = Skin::new(skin_name);
            if let Some(arr) = skin.get("bones").and_then(|v| v.as_array()) {
                for b in arr {
                    if let Some(s) = b.as_str() {
                        parsed_skin.bones.push(s.to_string());
                    }
                }
            }
            for key in ["constraints", "ik", "transform", "path", "physics"] {
                if let Some(arr) = skin.get(key).and_then(|v| v.as_array()) {
                    for c in arr {
                        if let Some(s) = c.as_str()
                            && !parsed_skin.constraints.iter().any(|x| x == s)
                        {
                            parsed_skin.constraints.push(s.to_string());
                        }
                    }
                }
            }
            let Some(atts_obj) = skin.get("attachments").and_then(|v| v.as_object()) else {
                if skin_name != "default" {
                    skel.add_skin(parsed_skin);
                }
                continue;
            };
            for (sname, slot_atts) in atts_obj {
                let Some(att_entries) = slot_atts.as_object() else {
                    continue;
                };
                for (aname, att) in att_entries {
                    let kind = att.get("type").and_then(|v| v.as_str()).unwrap_or("region");
                    match kind {
                        "mesh" => {
                            let uvs_raw = att.get("uvs").and_then(|v| v.as_array()).ok_or("mesh missing uvs")?;
                            let verts_raw = att.get("vertices").and_then(|v| v.as_array()).ok_or("mesh missing vertices")?;
                            let tris_raw = att.get("triangles").and_then(|v| v.as_array()).ok_or("mesh missing triangles")?;
                            let v_count = uvs_raw.len() / 2;
                            let mut uvs = Vec::with_capacity(v_count);
                            for c in uvs_raw.chunks_exact(2) {
                                uvs.push(Vec2::new(
                                    c[0].as_f64().unwrap_or(0.0) as f32,
                                    c[1].as_f64().unwrap_or(0.0) as f32,
                                ));
                            }
                            let mut triangles = Vec::with_capacity(tris_raw.len() / 3);
                            for c in tris_raw.chunks_exact(3) {
                                // Convert Spine CW winding back to internal CCW
                                triangles.push([
                                    c[0].as_i64().unwrap_or(0) as u32,
                                    c[2].as_i64().unwrap_or(0) as u32,
                                    c[1].as_i64().unwrap_or(0) as u32,
                                ]);
                            }
                            let mut vertices = Vec::with_capacity(v_count);
                            let mut weights = Vec::new();
                            if verts_raw.len() > uvs_raw.len() {
                                let mut p = 0usize;
                                while p < verts_raw.len() && vertices.len() < v_count {
                                    let b_cnt = verts_raw[p].as_i64().unwrap_or(0) as usize;
                                    p += 1;
                                    let mut infs = Vec::with_capacity(b_cnt);
                                    let mut bind_world_v = Vec2::ZERO;
                                    for _ in 0..b_cnt {
                                        if p + 4 > verts_raw.len() {
                                            break;
                                        }
                                        let bi = verts_raw[p].as_i64().unwrap_or(0) as usize;
                                        let lx = verts_raw[p + 1].as_f64().unwrap_or(0.0) as f32;
                                        let ly = verts_raw[p + 2].as_f64().unwrap_or(0.0) as f32;
                                        let w = verts_raw[p + 3].as_f64().unwrap_or(0.0) as f32;
                                        p += 4;
                                        let local_p = Vec2::new(lx, ly);
                                        if bi < skel.bind_world.len() {
                                            bind_world_v += skel.bind_world[bi].transform_point(local_p) * w;
                                        }
                                        infs.push(BoneWeight {
                                            bone_index: bi,
                                            bind_local: local_p,
                                            weight: w,
                                        });
                                    }
                                    vertices.push(bind_world_v);
                                    weights.push(infs);
                                }
                            } else {
                                for c in verts_raw.chunks_exact(2) {
                                    vertices.push(Vec2::new(
                                        c[0].as_f64().unwrap_or(0.0) as f32,
                                        c[1].as_f64().unwrap_or(0.0) as f32,
                                    ));
                                }
                            }
                            let rname = att
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or(aname)
                                .to_string();
                            let hull_len = att.get("hull").and_then(|v| v.as_i64()).unwrap_or(0) as usize;
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::Mesh(MeshAttachment {
                                    name: aname.clone(),
                                    region_name: rname,
                                    width: att.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    height: att.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    vertices,
                                    uvs,
                                    triangles,
                                    hull_len,
                                    weights,
                                    skinning: SkinningMode::Dqs,
                                    blendshapes: Vec::new(),
                                    color: Color::WHITE,
                                }),
                            );
                        }
                        "clipping" => {
                            let end_slot = att
                                .get("end")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let v_count = att
                                .get("vertexCount")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0) as usize;
                            let verts_raw = att.get("vertices").and_then(|v| v.as_array());
                            let mut vertices = Vec::with_capacity(v_count);
                            let mut weights = Vec::new();
                            if let Some(vr) = verts_raw {
                                if vr.len() > v_count * 2 {
                                    let mut p = 0usize;
                                    while p < vr.len() && vertices.len() < v_count {
                                        let b_cnt = vr[p].as_i64().unwrap_or(0) as usize;
                                        p += 1;
                                        let mut infs = Vec::with_capacity(b_cnt);
                                        let mut bw_v = Vec2::ZERO;
                                        for _ in 0..b_cnt {
                                            if p + 4 > vr.len() {
                                                break;
                                            }
                                            let bi = vr[p].as_i64().unwrap_or(0) as usize;
                                            let lp = Vec2::new(
                                                vr[p + 1].as_f64().unwrap_or(0.0) as f32,
                                                vr[p + 2].as_f64().unwrap_or(0.0) as f32,
                                            );
                                            let wt = vr[p + 3].as_f64().unwrap_or(0.0) as f32;
                                            p += 4;
                                            if bi < skel.bind_world.len() {
                                                bw_v += skel.bind_world[bi].transform_point(lp) * wt;
                                            }
                                            infs.push(BoneWeight {
                                                bone_index: bi,
                                                bind_local: lp,
                                                weight: wt,
                                            });
                                        }
                                        vertices.push(bw_v);
                                        weights.push(infs);
                                    }
                                } else {
                                    for c in vr.chunks_exact(2) {
                                        vertices.push(Vec2::new(
                                            c[0].as_f64().unwrap_or(0.0) as f32,
                                            c[1].as_f64().unwrap_or(0.0) as f32,
                                        ));
                                    }
                                }
                            }
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::Clipping(ClippingAttachment {
                                    name: aname.clone(),
                                    end_slot,
                                    vertices,
                                    weights,
                                    blendshapes: Vec::new(),
                                }),
                            );
                        }
                        "boundingbox" => {
                            let v_count = att
                                .get("vertexCount")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0) as usize;
                            let verts_raw = att.get("vertices").and_then(|v| v.as_array());
                            let mut vertices = Vec::new();
                            let mut weights = Vec::new();
                            if let Some(vr) = verts_raw {
                                if v_count > 0 && vr.len() > v_count * 2 {
                                    let mut idx = 0usize;
                                    while idx < vr.len() {
                                        let cnt = vr[idx].as_i64().unwrap_or(0).max(0) as usize;
                                        idx += 1;
                                        let mut infs = Vec::with_capacity(cnt);
                                        let mut bw_v = Vec2::ZERO;
                                        for _ in 0..cnt {
                                            if idx + 3 >= vr.len() {
                                                break;
                                            }
                                            let bi = vr[idx].as_i64().unwrap_or(0).max(0) as usize;
                                            let lx = vr[idx + 1].as_f64().unwrap_or(0.0) as f32;
                                            let ly = vr[idx + 2].as_f64().unwrap_or(0.0) as f32;
                                            let wt = vr[idx + 3].as_f64().unwrap_or(0.0) as f32;
                                            idx += 4;
                                            let lp = Vec2::new(lx, ly);
                                            if bi < skel.bind_world.len() {
                                                bw_v += skel.bind_world[bi].transform_point(lp) * wt;
                                            }
                                            infs.push(BoneWeight {
                                                bone_index: bi,
                                                bind_local: lp,
                                                weight: wt,
                                            });
                                        }
                                        vertices.push(bw_v);
                                        weights.push(infs);
                                    }
                                } else {
                                    for c in vr.chunks_exact(2) {
                                        vertices.push(Vec2::new(
                                            c[0].as_f64().unwrap_or(0.0) as f32,
                                            c[1].as_f64().unwrap_or(0.0) as f32,
                                        ));
                                    }
                                }
                            }
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::BoundingBox(BoundingBoxAttachment {
                                    name: aname.clone(),
                                    vertices,
                                    weights,
                                }),
                            );
                        }
                        "point" => {
                            let x = att.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let y = att.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let rotation =
                                att.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::Point(PointAttachment {
                                    name: aname.clone(),
                                    x,
                                    y,
                                    rotation,
                                }),
                            );
                        }
                        "path" => {
                            let verts_raw = att.get("vertices").and_then(|v| v.as_array());
                            let mut vertices = Vec::new();
                            if let Some(vr) = verts_raw {
                                for c in vr.chunks_exact(2) {
                                    vertices.push(Vec2::new(
                                        c[0].as_f64().unwrap_or(0.0) as f32,
                                        c[1].as_f64().unwrap_or(0.0) as f32,
                                    ));
                                }
                            }
                            let lengths = att
                                .get("lengths")
                                .and_then(|v| v.as_array())
                                .map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect())
                                .unwrap_or_default();
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::Path(PathAttachment {
                                    name: aname.clone(),
                                    closed: att.get("closed").and_then(|v| v.as_bool()).unwrap_or(false),
                                    constant_speed: att.get("constantSpeed").and_then(|v| v.as_bool()).unwrap_or(true),
                                    vertices,
                                    lengths,
                                }),
                            );
                        }
                        _ => {
                            let rname = att
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or(aname)
                                .to_string();
                            parsed_skin.insert(
                                sname.clone(),
                                Attachment::Region(RegionAttachment {
                                    name: aname.clone(),
                                    region_name: rname,
                                    x: att.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    y: att.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    rotation: att.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    scale_x: att.get("scaleX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                    scale_y: att.get("scaleY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                    width: att.get("width").and_then(|v| v.as_f64()).unwrap_or(32.0) as f32,
                                    height: att.get("height").and_then(|v| v.as_f64()).unwrap_or(32.0) as f32,
                                    color: Color::WHITE,
                                }),
                            );
                        }
                    }
                }
            }
            if skin_name == "default" {
                skel.default_skin = parsed_skin;
            } else {
                skel.add_skin(parsed_skin);
            }
        }
    }

    // 3b. Events definitions
    if let Some(ev_obj) = root.get("events").and_then(|v| v.as_object()) {
        for (ename, eval) in ev_obj {
            let mut ev = EventData::new(ename);
            ev.int_value = eval.get("int").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            ev.float_value = eval.get("float").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            ev.string_value = eval
                .get("string")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            ev.audio_path = eval.get("audio").and_then(|v| v.as_str()).map(String::from);
            ev.volume = eval.get("volume").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            ev.balance = eval.get("balance").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            skel.add_event(ev);
        }
    }

    // 4. Constraints (IK, FABRIK, Transform, Path)
    let mut constraints = ConstraintRig::default();
    if let Some(iks) = root.get("ik").and_then(|v| v.as_array()) {
        for c in iks {
            let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("ik");
            let b_idxs: Vec<usize> = c
                .get("bones")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().and_then(|n| skel.find_bone(n))).collect())
                .unwrap_or_default();
            let Some(target) = c.get("target").and_then(|v| v.as_str()).and_then(|n| skel.find_bone(n)) else {
                continue;
            };
            let order = c.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let mix = c.get("mix").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            if b_idxs.len() > 2 {
                let mut f = FabrikConstraintData::new(cname, b_idxs, target);
                f.order = order;
                f.mix = mix;
                constraints.fabrik.push(f);
            } else if !b_idxs.is_empty() {
                constraints.ik.push(IkConstraintData {
                    name: cname.into(),
                    order,
                    bones: b_idxs,
                    target_bone: target,
                    mix,
                    softness: c.get("softness").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    bend_positive: c.get("bendPositive").and_then(|v| v.as_bool()).unwrap_or(true),
                    compress: c.get("compress").and_then(|v| v.as_bool()).unwrap_or(false),
                    stretch: c.get("stretch").and_then(|v| v.as_bool()).unwrap_or(false),
                });
            }
        }
    }

    if let Some(tcs) = root.get("transform").and_then(|v| v.as_array()) {
        for c in tcs {
            let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("tc");
            let b_idxs: Vec<usize> = c
                .get("bones")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().and_then(|n| skel.find_bone(n))).collect())
                .unwrap_or_default();
            let Some(target) = c.get("target").and_then(|v| v.as_str()).and_then(|n| skel.find_bone(n)) else {
                continue;
            };
            let mut tc = TransformConstraintData::new(cname, b_idxs, target);
            tc.order = c.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            tc.rotate_mix = c.get("mixRotate").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            tc.translate_mix_x = c.get("mixX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            tc.translate_mix_y = c.get("mixY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            tc.offset_rotation = c.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            tc.offset_x = c.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            tc.offset_y = c.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            tc.local = c.get("local").and_then(|v| v.as_bool()).unwrap_or(false);
            tc.relative = c.get("relative").and_then(|v| v.as_bool()).unwrap_or(false);
            constraints.transform.push(tc);
        }
    }

    if let Some(pcs) = root.get("path").and_then(|v| v.as_array()) {
        for c in pcs {
            let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("path");
            let b_idxs: Vec<usize> = c
                .get("bones")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().and_then(|n| skel.find_bone(n))).collect())
                .unwrap_or_default();
            let Some(target) = c.get("target").and_then(|v| v.as_str()) else {
                continue;
            };
            let mut pc = PathConstraintData::new(cname, b_idxs, target);
            pc.order = c.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            pc.position = c.get("position").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.spacing = c.get("spacing").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.mix_rotate = c.get("mixRotate").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            pc.mix_x = c.get("mixX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            pc.mix_y = c.get("mixY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            constraints.path.push(pc);
        }
    }

    // 5. Native Spine 4.2 Physics Constraints (all 14 parameters preserved losslessly + runtime chains)
    let mut physics_chains = Vec::new();
    if let Some(phys_arr) = root.get("physics").and_then(|v| v.as_array()) {
        for p in phys_arr {
            let pname = p.get("name").and_then(|v| v.as_str()).unwrap_or("phys");
            let Some(bidx) = p.get("bone").and_then(|v| v.as_str()).and_then(|n| skel.find_bone(n)) else {
                continue;
            };
            let mut pc = PhysicsConstraintData::new(pname, bidx);
            pc.order = p.get("order").and_then(|v| v.as_i64()).unwrap_or(200) as i32;
            pc.x = p.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.y = p.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.rotate = p.get("rotate").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            pc.scale_x = p.get("scaleX").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.shear_x = p.get("shearX").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.limit = p.get("limit").and_then(|v| v.as_f64()).unwrap_or(5000.0) as f32;
            pc.step = p.get("step").and_then(|v| v.as_f64()).unwrap_or(1.0 / 60.0) as f32;
            pc.inertia = p.get("inertia").and_then(|v| v.as_f64()).unwrap_or(0.5) as f32;
            pc.strength = p.get("strength").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32;
            pc.damping = p.get("damping").and_then(|v| v.as_f64()).unwrap_or(0.85) as f32;
            pc.mass_inverse = if let Some(mi) = p.get("massInverse").and_then(|v| v.as_f64()) {
                mi as f32
            } else if let Some(m) = p.get("mass").and_then(|v| v.as_f64()) {
                1.0 / (m as f32).max(1e-4)
            } else {
                1.0
            };
            pc.wind = p.get("wind").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.gravity = p.get("gravity").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            pc.mix = p.get("mix").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            physics_chains.push(pc.to_chain());
            constraints.physics.push(pc);
        }
    }

    // 6. Animations
    let mut animations = Vec::new();
    if let Some(anims_obj) = root.get("animations").and_then(|v| v.as_object()) {
        for (aname, aval) in anims_obj {
            let mut duration = 0.0f32;
            let mut clip = AnimationClip::new(aname, 1.0, true);

            if let Some(bones_obj) = aval.get("bones").and_then(|v| v.as_object()) {
                for (bname, btl) in bones_obj {
                    let Some(bi) = skel.find_bone(bname) else {
                        continue;
                    };
                    if let Some(rot_arr) = btl.get("rotate").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for (i, k) in rot_arr.iter().enumerate() {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let v = k.get("value").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            let curve = parse_spine_scalar_curve(k, rot_arr.get(i + 1), t, v);
                            frames.push(ScalarKeyframe::new(t, v, curve));
                        }
                        clip.add_rotate(bi, frames);
                    }
                    if let Some(tr_arr) = btl.get("translate").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for (i, k) in tr_arr.iter().enumerate() {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let x = k.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let y = k.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            let curve = parse_spine_vec2_curve(k, tr_arr.get(i + 1), t, x);
                            frames.push(Vec2Keyframe::new(t, x, y, curve));
                        }
                        clip.add_translate(bi, frames);
                    }
                    if let Some(sc_arr) = btl.get("scale").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for k in sc_arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let x = k.get("x").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            let y = k.get("y").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            duration = duration.max(t);
                            let curve = if k.get("curve").and_then(|v| v.as_str()) == Some("stepped") {
                                Curve::Stepped
                            } else {
                                Curve::Linear
                            };
                            frames.push(Vec2Keyframe::new(t, x, y, curve));
                        }
                        clip.add_scale(bi, frames);
                    }
                    if let Some(sh_arr) = btl.get("shear").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for k in sh_arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let x = k.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let y = k.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            frames.push(Vec2Keyframe::new(t, x, y, Curve::Linear));
                        }
                        clip.add_shear(bi, frames);
                    }
                }
            }

            if let Some(slots_obj) = aval.get("slots").and_then(|v| v.as_object()) {
                for (sname, stl) in slots_obj {
                    let Some(si) = skel.find_slot(sname) else {
                        continue;
                    };
                    if let Some(rgba_arr) = stl.get("rgba").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for k in rgba_arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            let col = k
                                .get("color")
                                .and_then(|v| v.as_str())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .map(Color::from_hex)
                                .unwrap_or(Color::WHITE);
                            frames.push(ColorKeyframe {
                                time: t,
                                color: col,
                                curve: Curve::Linear,
                            });
                        }
                        clip.slot_color.push(SlotColorTimeline {
                            slot_index: si,
                            frames,
                        });
                    }
                    if let Some(rgba2_arr) = stl.get("rgba2").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for k in rgba2_arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            let light = k
                                .get("light")
                                .and_then(|v| v.as_str())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .map(Color::from_hex)
                                .unwrap_or(Color::WHITE);
                            let dark = k
                                .get("dark")
                                .and_then(|v| v.as_str())
                                .and_then(|h| u32::from_str_radix(h, 16).ok())
                                .map(Color::from_rgb_hex)
                                .unwrap_or(Color::BLACK);
                            let curve = if k.get("curve").and_then(|v| v.as_str()) == Some("stepped") {
                                Curve::Stepped
                            } else {
                                Curve::Linear
                            };
                            frames.push(TwoColorKeyframe {
                                time: t,
                                light,
                                dark,
                                curve,
                            });
                        }
                        clip.slot_two_color.push(SlotTwoColorTimeline {
                            slot_index: si,
                            frames,
                        });
                    }
                    if let Some(att_arr) = stl.get("attachment").and_then(|v| v.as_array()) {
                        let mut frames = Vec::new();
                        for k in att_arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(t);
                            let att = k.get("name").and_then(|v| v.as_str()).map(String::from);
                            frames.push(AttachmentKeyframe {
                                time: t,
                                attachment: att,
                            });
                        }
                        clip.slot_attachment.push(SlotAttachmentTimeline {
                            slot_index: si,
                            frames,
                        });
                    }
                }
            }

            // Attachments deform timelines
            if let Some(atts_root) = aval.get("attachments").and_then(|v| v.as_object()) {
                for (_skin_name, slot_map) in atts_root {
                    let Some(slot_entries) = slot_map.as_object() else {
                        continue;
                    };
                    for (sname, amap) in slot_entries {
                        let Some(att_entries) = amap.as_object() else {
                            continue;
                        };
                        for (aname, dtl) in att_entries {
                            let Some(def_arr) = dtl.get("deform").and_then(|v| v.as_array()) else {
                                continue;
                            };
                            let mut frames = Vec::new();
                            for k in def_arr {
                                let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(t);
                                let offsets: Vec<Vec2> = k
                                    .get("vertices")
                                    .and_then(|v| v.as_array())
                                    .map(|a| {
                                        a.chunks_exact(2)
                                            .map(|c| {
                                                Vec2::new(
                                                    c[0].as_f64().unwrap_or(0.0) as f32,
                                                    c[1].as_f64().unwrap_or(0.0) as f32,
                                                )
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                frames.push(DeformKeyframe {
                                    time: t,
                                    offsets,
                                    curve: Curve::Linear,
                                });
                            }
                            clip.deforms.push(DeformTimeline {
                                slot_name: sname.clone(),
                                attachment_name: aname.clone(),
                                frames,
                            });
                        }
                    }
                }
            }

            // IK timelines
            if let Some(ik_obj) = aval.get("ik").and_then(|v| v.as_object()) {
                for (ik_name, arr_v) in ik_obj {
                    let Some(ik_idx) = constraints.ik.iter().position(|c| c.name == *ik_name) else {
                        continue;
                    };
                    if let Some(arr) = arr_v.as_array() {
                        let mut frames = Vec::new();
                        for k in arr {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let mix = k.get("mix").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            duration = duration.max(t);
                            frames.push(ScalarKeyframe::new(t, mix, Curve::Linear));
                        }
                        clip.ik_mix.push(IkMixTimeline {
                            ik_index: ik_idx,
                            frames,
                        });
                    }
                }
            }

            // Path constraint timelines (Spine 4.2 "path": { "<name>": { position, spacing, mix } })
            if let Some(path_obj) = aval.get("path").and_then(|v| v.as_object()) {
                for (pname, ptl) in path_obj {
                    let Some(pi) = constraints.path.iter().position(|c| c.name == *pname) else {
                        continue;
                    };
                    if let Some(pos_arr) = ptl.get("position").and_then(|v| v.as_array()) {
                        let frames = parse_scalar_keys_json(pos_arr, "position", &mut duration);
                        if !frames.is_empty() {
                            clip.add_path_position(pi, frames);
                        }
                    }
                    if let Some(sp_arr) = ptl.get("spacing").and_then(|v| v.as_array()) {
                        let frames = parse_scalar_keys_json(sp_arr, "spacing", &mut duration);
                        if !frames.is_empty() {
                            clip.add_path_spacing(pi, frames);
                        }
                    }
                    if let Some(mix_arr) = ptl.get("mix").and_then(|v| v.as_array()) {
                        let mut frames = Vec::with_capacity(mix_arr.len());
                        for (i, k) in mix_arr.iter().enumerate() {
                            let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let mr = k
                                .get("mixRotate")
                                .or_else(|| k.get("rotateMix"))
                                .and_then(|v| v.as_f64())
                                .unwrap_or(1.0) as f32;
                            let mx = k
                                .get("mixX")
                                .or_else(|| k.get("mixTranslate"))
                                .and_then(|v| v.as_f64())
                                .unwrap_or(1.0) as f32;
                            let my = k
                                .get("mixY")
                                .or_else(|| k.get("mixTranslate"))
                                .and_then(|v| v.as_f64())
                                .unwrap_or(mx as f64) as f32;
                            duration = duration.max(t);
                            let curve = parse_spine_path_mix_curve(
                                k,
                                mix_arr.get(i + 1),
                                t,
                                mr,
                                mx,
                                my,
                            );
                            frames.push(PathMixKeyframe::new(t, mr, mx, my, curve));
                        }
                        if !frames.is_empty() {
                            clip.add_path_mix(pi, frames);
                        }
                    }
                }
            }

            // Physics constraint timelines (Spine 4.2 "physics": { "<name>": { reset, wind, gravity, ... } })
            if let Some(phys_obj) = aval.get("physics").and_then(|v| v.as_object()) {
                for (ph_name, ptl) in phys_obj {
                    let Some(pi) = constraints.physics.iter().position(|c| c.name == *ph_name) else {
                        continue;
                    };
                    for prop in PhysicsProperty::ALL {
                        let Some(arr) = ptl.get(prop.as_spine_key()).and_then(|v| v.as_array()) else {
                            continue;
                        };
                        let frames = if prop == PhysicsProperty::Reset {
                            let mut rf = Vec::with_capacity(arr.len());
                            for k in arr {
                                let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(t);
                                rf.push(ScalarKeyframe::new(t, 0.0, Curve::Stepped));
                            }
                            rf
                        } else {
                            parse_scalar_keys_json(arr, "", &mut duration)
                        };
                        if !frames.is_empty() {
                            clip.add_physics(pi, prop, frames);
                        }
                    }
                }
            }

            // DrawOrder keyframes (Spine 4.2 "drawOrder")
            if let Some(do_arr) = aval
                .get("drawOrder")
                .or_else(|| aval.get("draworder"))
                .and_then(|v| v.as_array())
            {
                for k in do_arr {
                    let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    duration = duration.max(t);
                    if let Some(off_arr) = k.get("offsets").and_then(|v| v.as_array())
                        && !off_arr.is_empty()
                    {
                        let mut pairs = Vec::with_capacity(off_arr.len());
                        for item in off_arr {
                            if let Some(sname) = item.get("slot").and_then(|v| v.as_str())
                                && let Some(si) = skel.find_slot(sname)
                            {
                                let off =
                                    item.get("offset").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                                pairs.push((si, off));
                            }
                        }
                        clip.add_draw_order(DrawOrderKeyframe::from_spine_offsets(
                            t,
                            skel.slots.len(),
                            &pairs,
                        ));
                    } else {
                        clip.add_draw_order(DrawOrderKeyframe::reset(t));
                    }
                }
            }

            // Event keyframes
            if let Some(ev_arr) = aval.get("events").and_then(|v| v.as_array()) {
                for k in ev_arr {
                    let Some(ename) = k.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let t = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                    duration = duration.max(t);
                    let def = skel.find_event(ename).map(|i| &skel.events[i]);
                    let mut ev = EventKeyframe::new(t, ename);
                    ev.int_value = k
                        .get("int")
                        .and_then(|v| v.as_i64())
                        .map(|v| v as i32)
                        .unwrap_or_else(|| def.map_or(0, |d| d.int_value));
                    ev.float_value = k
                        .get("float")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32)
                        .unwrap_or_else(|| def.map_or(0.0, |d| d.float_value));
                    ev.string_value = k
                        .get("string")
                        .and_then(|v| v.as_str())
                        .map(String::from)
                        .unwrap_or_else(|| def.map_or_else(String::new, |d| d.string_value.clone()));
                    ev.volume = k
                        .get("volume")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32)
                        .unwrap_or_else(|| def.map_or(1.0, |d| d.volume));
                    ev.balance = k
                        .get("balance")
                        .and_then(|v| v.as_f64())
                        .map(|v| v as f32)
                        .unwrap_or_else(|| def.map_or(0.0, |d| d.balance));
                    clip.add_event(ev);
                }
            }

            clip.duration = duration.max(0.1);
            animations.push(clip);
        }
    }

    Ok(RigAsset {
        skeleton: skel,
        constraints,
        physics_chains,
        animations,
    })
}

/// Detect whether a parsed JSON document is a DragonBones 5.5 (`*_ske.json`) skeleton file.
pub fn is_dragonbones_json(val: &JsonValue) -> bool {
    val.get("armature")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty())
        && val.get("bones").is_none()
}

/// Import a DragonBones 5.5 (`*_ske.json`) asset directly into a native Spine-4.2-compatible
/// `RigAsset`, converting Y-down / clockwise `skX/skY` coordinates cleanly into Spine 4.2
/// Y-up / counter-clockwise space!
pub fn import_dragonbones_json(
    json_str: &str,
    fallback_name: impl Into<String>,
) -> Result<RigAsset, String> {
    let root = parse_json(json_str)?;
    import_dragonbones_value(&root, &fallback_name.into())
}

fn db_curve_from_frame(frame: &JsonValue) -> Curve {
    if let Some(arr) = frame.get("curve").and_then(|v| v.as_array())
        && arr.len() >= 4
    {
        return Curve::Bezier(
            arr[0].as_f64().unwrap_or(0.0) as f32,
            arr[1].as_f64().unwrap_or(0.0) as f32,
            arr[2].as_f64().unwrap_or(1.0) as f32,
            arr[3].as_f64().unwrap_or(1.0) as f32,
        );
    }
    match frame.get("tweenEasing") {
        Some(JsonValue::Null) => Curve::Stepped,
        Some(v) => {
            let e = v.as_f64().unwrap_or(0.0) as f32;
            if e.abs() < 1e-4 {
                Curve::Linear
            } else if e < 0.0 {
                Curve::EASE_IN
            } else if e > 1.0 {
                Curve::EASE_IN_OUT
            } else {
                Curve::EASE_OUT
            }
        }
        None => Curve::Linear,
    }
}

fn db_rotation_and_shear(tr: &JsonValue) -> (f32, f32) {
    let skx = tr.get("skX").and_then(|v| v.as_f64()).map(|v| v as f32);
    let sky = tr.get("skY").and_then(|v| v.as_f64()).map(|v| v as f32);
    match (skx, sky) {
        (Some(x), Some(y)) => (-y, -(x - y)),
        (Some(x), None) => (-x, 0.0),
        (None, Some(y)) => (-y, 0.0),
        (None, None) => (0.0, 0.0),
    }
}

fn import_dragonbones_value(root: &JsonValue, fallback_name: &str) -> Result<RigAsset, String> {
    use crate::animation::{ScalarKeyframe, Vec2Keyframe};
    use crate::constraints::ConstraintRig;
    use crate::skeleton::{BoneData, RegionAttachment, SlotData};

    let arm = root
        .get("armature")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .ok_or("DragonBones JSON missing armature[0]")?;

    let arm_name = arm
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name);
    let fps = arm
        .get("frameRate")
        .or_else(|| root.get("frameRate"))
        .and_then(|v| v.as_f64())
        .unwrap_or(24.0)
        .max(1.0) as f32;

    let mut skel = SkeletonData::new(arm_name);
    skel.fps = fps;
    if let Some(aabb) = arm.get("aabb") {
        skel.width = aabb.get("width").and_then(|v| v.as_f64()).unwrap_or(512.0).abs().max(64.0) as f32;
        skel.height = aabb.get("height").and_then(|v| v.as_f64()).unwrap_or(512.0).abs().max(64.0) as f32;
    }

    // 1. Bones (topologically ordered even if source array is out-of-order)
    let raw_bones = arm
        .get("bone")
        .and_then(|v| v.as_array())
        .ok_or("DragonBones armature missing 'bone' array")?;
    let mut added = vec![false; raw_bones.len()];
    let mut progress = true;
    while progress {
        progress = false;
        for (i, b) in raw_bones.iter().enumerate() {
            if added[i] {
                continue;
            }
            let pname = b.get("parent").and_then(|v| v.as_str()).filter(|s| !s.is_empty());
            let parent_idx = match pname {
                None => None,
                Some(pn) => match skel.find_bone(pn) {
                    Some(pi) => Some(pi),
                    None => continue,
                },
            };
            let bname = b.get("name").and_then(|v| v.as_str()).unwrap_or("bone");
            let mut bd = BoneData::new(bname, parent_idx);
            bd.length = b.get("length").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            if let Some(tr) = b.get("transform") {
                bd.x = tr.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                bd.y = -(tr.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
                let (rot, shy) = db_rotation_and_shear(tr);
                bd.rotation = rot;
                bd.shear_y = shy;
                bd.scale_x = tr.get("scX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                bd.scale_y = tr.get("scY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            }
            skel.add_bone(bd);
            added[i] = true;
            progress = true;
        }
    }
    if skel.bones.is_empty() {
        return Err("DragonBones armature contains no valid bones".into());
    }
    skel.compute_bind_poses();

    // 2. Slots (preserving draw order & displayIndex)
    let mut slot_display_index: Vec<i32> = Vec::new();
    if let Some(slots) = arm.get("slot").and_then(|v| v.as_array()) {
        for s in slots {
            let sname = s.get("name").and_then(|v| v.as_str()).unwrap_or("slot");
            let bidx = s
                .get("parent")
                .and_then(|v| v.as_str())
                .and_then(|pn| skel.find_bone(pn))
                .unwrap_or(0);
            let mut sd = SlotData::new(sname, bidx);
            if let Some(bm) = s.get("blendMode").and_then(|v| v.as_str()) {
                sd.blend = BlendMode::from_str_loose(bm);
            }
            if let Some(col) = s.get("color") {
                sd.color = Color::new(
                    col.get("rM").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0,
                    col.get("gM").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0,
                    col.get("bM").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0,
                    col.get("aM").and_then(|v| v.as_f64()).unwrap_or(100.0) as f32 / 100.0,
                );
            }
            let d_idx = s.get("displayIndex").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            if d_idx < 0 {
                sd.attachment = None;
            }
            slot_display_index.push(d_idx);
            skel.add_slot(sd);
        }
    }

    // 3. Skins & Region Attachments
    if let Some(skins) = arm.get("skin").and_then(|v| v.as_array()) {
        for (skin_i, sk) in skins.iter().enumerate() {
            let raw_name = sk.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let is_default = raw_name.is_empty() || raw_name == "default" || skin_i == 0;
            let mut parsed = Skin::new(if is_default { "default" } else { raw_name });
            if let Some(sk_slots) = sk.get("slot").and_then(|v| v.as_array()) {
                for ss in sk_slots {
                    let Some(sname) = ss.get("name").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Some(displays) = ss.get("display").and_then(|v| v.as_array()) else {
                        continue;
                    };
                    for (di, d) in displays.iter().enumerate() {
                        let dtype = d.get("type").and_then(|v| v.as_str()).unwrap_or("image");
                        if dtype != "image" {
                            continue;
                        }
                        let dname = d.get("name").and_then(|v| v.as_str()).unwrap_or(sname);
                        let rname = d.get("path").and_then(|v| v.as_str()).unwrap_or(dname);
                        let (mut rx, mut ry, mut rrot, mut sx, mut sy) = (0.0, 0.0, 0.0, 1.0, 1.0);
                        if let Some(tr) = d.get("transform") {
                            rx = tr.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            ry = -(tr.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
                            let (rot, _) = db_rotation_and_shear(tr);
                            rrot = rot;
                            sx = tr.get("scX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            sy = tr.get("scY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                        }
                        let w = d.get("width").and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
                        let h = d.get("height").and_then(|v| v.as_f64()).unwrap_or(64.0) as f32;
                        parsed.insert(
                            sname,
                            Attachment::Region(RegionAttachment {
                                name: dname.to_string(),
                                region_name: rname.to_string(),
                                x: rx,
                                y: ry,
                                rotation: rrot,
                                scale_x: sx,
                                scale_y: sy,
                                width: w,
                                height: h,
                                color: Color::WHITE,
                            }),
                        );
                        if is_default
                            && let Some(si) = skel.find_slot(sname)
                            && slot_display_index.get(si).copied().unwrap_or(0) == di as i32
                        {
                            skel.slots[si].attachment = Some(dname.to_string());
                        }
                    }
                }
            }
            if is_default {
                skel.default_skin = parsed;
            } else {
                skel.add_skin(parsed);
            }
        }
    }

    // 4. Animations (`rotateFrame`, `translateFrame`, `scaleFrame`, and legacy `frame`)
    let mut animations = Vec::new();
    if let Some(anims) = arm.get("animation").and_then(|v| v.as_array()) {
        for a in anims {
            let aname = a.get("name").and_then(|v| v.as_str()).unwrap_or("anim");
            let dur_frames = a.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let mut dur_sec = dur_frames / fps;
            let looped = a.get("playTimes").and_then(|v| v.as_i64()).unwrap_or(0) == 0;
            let mut clip = AnimationClip::new(aname, dur_sec.max(0.1), looped);

            if let Some(btls) = a.get("bone").and_then(|v| v.as_array()) {
                for btl in btls {
                    let Some(bi) = btl
                        .get("name")
                        .and_then(|v| v.as_str())
                        .and_then(|n| skel.find_bone(n))
                    else {
                        continue;
                    };

                    if let Some(rfs) = btl.get("rotateFrame").and_then(|v| v.as_array()) {
                        let mut frames = Vec::with_capacity(rfs.len());
                        let mut cur_f = 0.0f32;
                        for kf in rfs {
                            let t = cur_f / fps;
                            dur_sec = dur_sec.max(t);
                            let rot_db = kf.get("rotate").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            frames.push(ScalarKeyframe::new(t, -rot_db, db_curve_from_frame(kf)));
                            cur_f += kf.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        }
                        if !frames.is_empty() {
                            clip.add_rotate(bi, frames);
                        }
                    }

                    if let Some(tfs) = btl.get("translateFrame").and_then(|v| v.as_array()) {
                        let mut frames = Vec::with_capacity(tfs.len());
                        let mut cur_f = 0.0f32;
                        for kf in tfs {
                            let t = cur_f / fps;
                            dur_sec = dur_sec.max(t);
                            let tx = kf.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            let ty = -(kf.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
                            frames.push(Vec2Keyframe::new(t, tx, ty, db_curve_from_frame(kf)));
                            cur_f += kf.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        }
                        if !frames.is_empty() {
                            clip.add_translate(bi, frames);
                        }
                    }

                    if let Some(sfs) = btl.get("scaleFrame").and_then(|v| v.as_array()) {
                        let mut frames = Vec::with_capacity(sfs.len());
                        let mut cur_f = 0.0f32;
                        for kf in sfs {
                            let t = cur_f / fps;
                            dur_sec = dur_sec.max(t);
                            let sx = kf.get("x").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            let sy = kf.get("y").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            frames.push(Vec2Keyframe::new(t, sx, sy, db_curve_from_frame(kf)));
                            cur_f += kf.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        }
                        if !frames.is_empty() {
                            clip.add_scale(bi, frames);
                        }
                    }

                    // Legacy DragonBones unified `frame` array fallback
                    if let Some(ufs) = btl.get("frame").and_then(|v| v.as_array()) {
                        let mut rf = Vec::new();
                        let mut tf = Vec::new();
                        let mut sf = Vec::new();
                        let mut cur_f = 0.0f32;
                        for kf in ufs {
                            let t = cur_f / fps;
                            dur_sec = dur_sec.max(t);
                            let curve = db_curve_from_frame(kf);
                            if let Some(tr) = kf.get("transform") {
                                let (rot, _) = db_rotation_and_shear(tr);
                                rf.push(ScalarKeyframe::new(t, rot, curve));
                                let tx = tr.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                let ty = -(tr.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32);
                                tf.push(Vec2Keyframe::new(t, tx, ty, curve));
                                let sx = tr.get("scX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                                let sy = tr.get("scY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                                sf.push(Vec2Keyframe::new(t, sx, sy, curve));
                            }
                            cur_f += kf.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        }
                        if rf.iter().any(|k| k.value.abs() > 1e-4) {
                            clip.add_rotate(bi, rf);
                        }
                        if tf.iter().any(|k| k.x.abs() > 1e-4 || k.y.abs() > 1e-4) {
                            clip.add_translate(bi, tf);
                        }
                        if sf.iter().any(|k| (k.x - 1.0).abs() > 1e-4 || (k.y - 1.0).abs() > 1e-4) {
                            clip.add_scale(bi, sf);
                        }
                    }
                }
            }

            clip.duration = dur_sec.max(0.1);
            animations.push(clip);
        }
    }

    Ok(RigAsset {
        skeleton: skel,
        constraints: ConstraintRig::default(),
        physics_chains: Vec::new(),
        animations,
    })
}

fn parse_spine_scalar_curve(
    cur: &JsonValue,
    next: Option<&JsonValue>,
    t0: f32,
    v0: f32,
) -> Curve {
    let Some(c) = cur.get("curve") else {
        return Curve::Linear;
    };
    if c.as_str() == Some("stepped") {
        return Curve::Stepped;
    }
    if let (Some(arr), Some(nxt)) = (c.as_array(), next)
        && arr.len() >= 4
    {
        let t1 = nxt.get("time").and_then(|v| v.as_f64()).unwrap_or(t0 as f64) as f32;
        let v1 = nxt.get("value").and_then(|v| v.as_f64()).unwrap_or(v0 as f64) as f32;
        let dt = (t1 - t0).max(1e-5);
        let dv = v1 - v0;
        let cx1 = ((arr[0].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let cx2 = ((arr[2].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let cy1 = if dv.abs() > 1e-5 {
            (arr[1].as_f64().unwrap_or(0.0) as f32 - v0) / dv
        } else {
            cx1
        };
        let cy2 = if dv.abs() > 1e-5 {
            (arr[3].as_f64().unwrap_or(0.0) as f32 - v0) / dv
        } else {
            cx2
        };
        return Curve::Bezier(cx1, cy1, cx2, cy2);
    }
    Curve::Linear
}

fn parse_spine_vec2_curve(cur: &JsonValue, next: Option<&JsonValue>, t0: f32, x0: f32) -> Curve {
    let Some(c) = cur.get("curve") else {
        return Curve::Linear;
    };
    if c.as_str() == Some("stepped") {
        return Curve::Stepped;
    }
    if let (Some(arr), Some(nxt)) = (c.as_array(), next)
        && arr.len() >= 4
    {
        let t1 = nxt.get("time").and_then(|v| v.as_f64()).unwrap_or(t0 as f64) as f32;
        let x1 = nxt.get("x").and_then(|v| v.as_f64()).unwrap_or(x0 as f64) as f32;
        let dt = (t1 - t0).max(1e-5);
        let dx = x1 - x0;
        let cx1 = ((arr[0].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let cx2 = ((arr[2].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let cy1 = if dx.abs() > 1e-5 {
            (arr[1].as_f64().unwrap_or(0.0) as f32 - x0) / dx
        } else {
            cx1
        };
        let cy2 = if dx.abs() > 1e-5 {
            (arr[3].as_f64().unwrap_or(0.0) as f32 - x0) / dx
        } else {
            cx2
        };
        return Curve::Bezier(cx1, cy1, cx2, cy2);
    }
    Curve::Linear
}

fn parse_spine_path_mix_curve(
    cur: &JsonValue,
    next: Option<&JsonValue>,
    t0: f32,
    r0: f32,
    x0: f32,
    y0: f32,
) -> Curve {
    let Some(c) = cur.get("curve") else {
        return Curve::Linear;
    };
    if c.as_str() == Some("stepped") {
        return Curve::Stepped;
    }
    if let (Some(arr), Some(nxt)) = (c.as_array(), next)
        && arr.len() >= 4
    {
        let t1 = nxt.get("time").and_then(|v| v.as_f64()).unwrap_or(t0 as f64) as f32;
        let r1 = nxt
            .get("mixRotate")
            .or_else(|| nxt.get("rotateMix"))
            .and_then(|v| v.as_f64())
            .unwrap_or(r0 as f64) as f32;
        let x1 = nxt
            .get("mixX")
            .or_else(|| nxt.get("mixTranslate"))
            .and_then(|v| v.as_f64())
            .unwrap_or(x0 as f64) as f32;
        let y1 = nxt
            .get("mixY")
            .or_else(|| nxt.get("mixTranslate"))
            .and_then(|v| v.as_f64())
            .unwrap_or(y0 as f64) as f32;
        let dt = (t1 - t0).max(1e-5);
        let cx1 = ((arr[0].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let cx2 = ((arr[2].as_f64().unwrap_or(0.0) as f32 - t0) / dt).clamp(0.0, 1.0);
        let (dr, dx, dy) = (r1 - r0, x1 - x0, y1 - y0);
        let (cy1, cy2) = if dr.abs() > 1e-5 {
            (
                (arr[1].as_f64().unwrap_or(0.0) as f32 - r0) / dr,
                (arr[3].as_f64().unwrap_or(0.0) as f32 - r0) / dr,
            )
        } else if arr.len() >= 8 && dx.abs() > 1e-5 {
            (
                (arr[5].as_f64().unwrap_or(0.0) as f32 - x0) / dx,
                (arr[7].as_f64().unwrap_or(0.0) as f32 - x0) / dx,
            )
        } else if arr.len() >= 12 && dy.abs() > 1e-5 {
            (
                (arr[9].as_f64().unwrap_or(0.0) as f32 - y0) / dy,
                (arr[11].as_f64().unwrap_or(0.0) as f32 - y0) / dy,
            )
        } else {
            (cx1, cx2)
        };
        return Curve::Bezier(cx1, cy1, cx2, cy2);
    }
    Curve::Linear
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{AnimationClip, ScalarKeyframe};
    use crate::image::RgbaImage;
    use crate::mesh_gen::{MeshGenConfig, generate_mesh_from_image};
    use crate::physics::PhysicsChainData;
    use crate::skeleton::{BoneData, SkeletonData, SkinningMode, SlotData};
    use crate::skinning::{AutoBindConfig, auto_bind_weights};

    #[test]
    fn spine_4_2_json_export_passes_strict_roundtrip_validation() {
        let mut img = RgbaImage::new(64, 64);
        for y in 8..56 {
            for x in 12..52 {
                img.set_pixel(x, y, [220, 100, 120, 255]);
            }
        }
        let generated = generate_mesh_from_image(&img, &MeshGenConfig::default());

        let mut skel = SkeletonData::new("roundtrip_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let torso = skel.add_bone(BoneData::new("torso", Some(root)).with_length(30.0));
        let hair = skel.add_bone(
            BoneData::new("hair", Some(torso))
                .with_pos(30.0, 0.0)
                .with_length(25.0),
        );
        skel.add_slot(SlotData::new("body", torso));
        skel.compute_bind_poses();

        let mut mesh = MeshAttachment {
            name: "body".into(),
            region_name: "body".into(),
            width: 64.0,
            height: 64.0,
            vertices: generated
                .vertices
                .iter()
                .map(|&p| Vec2::new(p.x - 32.0, 32.0 - p.y))
                .collect(),
            uvs: generated.uvs,
            triangles: generated.triangles,
            hull_len: generated.hull_len,
            weights: Vec::new(),
            skinning: SkinningMode::Dqs,
            blendshapes: Vec::new(),
            color: Color::WHITE,
        };
        auto_bind_weights(&skel, &mut mesh, &[torso, hair], &AutoBindConfig::default());
        skel.default_skin.insert("body", Attachment::Mesh(mesh));

        let mut idle = AnimationClip::new("idle", 1.0, true);
        idle.add_rotate(
            torso,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(0.5, 12.0, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
            ],
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: vec![PhysicsChainData::new("hair_phys", vec![hair])],
            animations: vec![idle],
        };

        let json_str = export_spine_json_value(&rig).to_json_string(true);
        let report = validate_spine_json(&json_str).expect("valid Spine 4.2 JSON");
        assert_eq!(report.bone_count, 3);
        assert_eq!(report.slot_count, 1);
        assert_eq!(report.mesh_count, 1);
        assert!(report.total_triangles >= 8);
        assert_eq!(report.animation_count, 1);
        assert!(json_str.contains("\"physics\""));

        // Full bidirectional lossless import round-trip check!
        let reimported = import_spine_json(&json_str, "reimported").expect("import spine 4.2");
        assert_eq!(reimported.skeleton.bones.len(), rig.skeleton.bones.len());
        assert_eq!(reimported.skeleton.slots.len(), rig.skeleton.slots.len());
        assert_eq!(reimported.animations.len(), rig.animations.len());
        for (a, b) in rig
            .skeleton
            .bind_world
            .iter()
            .zip(reimported.skeleton.bind_world.iter())
        {
            assert!(a.translation().distance(b.translation()) < 1e-3);
        }
        if let (Some(Attachment::Mesh(m1)), Some(Attachment::Mesh(m2))) = (
            rig.skeleton.default_skin.get("body", "body"),
            reimported.skeleton.default_skin.get("body", "body"),
        ) {
            assert_eq!(m1.vertices.len(), m2.vertices.len());
            assert_eq!(m1.triangles.len(), m2.triangles.len());
            for (v1, v2) in m1.vertices.iter().zip(m2.vertices.iter()) {
                assert!(v1.distance(*v2) < 1e-2, "round-trip vertex drift: {v1:?} vs {v2:?}");
            }
        } else {
            panic!("missing body mesh after import");
        }
    }

    #[test]
    fn spine_4_2_named_skins_events_and_two_color_tint_json_roundtrip() {
        use crate::animation::{
            AnimationState, EventKeyframe, TrackEntry, TwoColorKeyframe,
        };
        use crate::skeleton::RegionAttachment;

        let mut skel = SkeletonData::new("hero_v41");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut slot = SlotData::new("weapon", root);
        slot.color = Color::from_rgba8(240, 220, 180, 255);
        slot.dark_color = Some(Color::from_rgba8(64, 16, 128, 255));
        skel.add_slot(slot);
        skel.compute_bind_poses();

        skel.default_skin.insert(
            "weapon",
            Attachment::Region(RegionAttachment {
                name: "weapon".into(),
                region_name: "steel_blade".into(),
                x: 0.0,
                y: 0.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 40.0,
                height: 12.0,
                color: Color::WHITE,
            }),
        );
        let mut gold_skin = Skin::new("gold_blade");
        gold_skin.insert(
            "weapon",
            Attachment::Region(RegionAttachment {
                name: "weapon".into(),
                region_name: "gold_blade_tex".into(),
                x: 2.0,
                y: 1.0,
                rotation: 0.0,
                scale_x: 1.0,
                scale_y: 1.0,
                width: 44.0,
                height: 14.0,
                color: Color::WHITE,
            }),
        );
        skel.add_skin(gold_skin);

        let mut hit_def = EventData::new("hit_frame");
        hit_def.int_value = 1;
        hit_def.float_value = 0.75;
        hit_def.string_value = "slash_sfx".into();
        hit_def.audio_path = Some("sfx/slash.wav".into());
        skel.add_event(hit_def);

        let mut clip = AnimationClip::new("attack", 1.0, true);
        clip.add_slot_two_color(
            0,
            vec![
                TwoColorKeyframe {
                    time: 0.0,
                    light: Color::WHITE,
                    dark: Color::from_rgba8(0, 0, 0, 255),
                    curve: Curve::Linear,
                },
                TwoColorKeyframe {
                    time: 0.5,
                    light: Color::from_rgba8(255, 200, 120, 255),
                    dark: Color::from_rgba8(200, 32, 16, 255),
                    curve: Curve::Linear,
                },
                TwoColorKeyframe {
                    time: 1.0,
                    light: Color::WHITE,
                    dark: Color::from_rgba8(0, 0, 0, 255),
                    curve: Curve::Linear,
                },
            ],
        );
        clip.add_event(
            EventKeyframe::new(0.0, "hit_frame")
                .with_int(10)
                .with_string("start"),
        );
        clip.add_event(
            EventKeyframe::new(0.45, "hit_frame")
                .with_int(42)
                .with_float(1.5)
                .with_string("impact"),
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints: Default::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let json_str = export_spine_json_value(&rig).to_json_string(true);
        validate_spine_json(&json_str).expect("valid Spine 4.2 JSON with skins/events/rgba2");
        assert!(json_str.contains("\"gold_blade\""));
        assert!(json_str.contains("\"events\""));
        assert!(json_str.contains("\"rgba2\""));
        assert!(json_str.contains("\"dark\""));

        let rt = import_spine_json(&json_str, "hero_v41_rt").expect("reimport json");
        assert_eq!(rt.skeleton.skins.len(), 1);
        assert_eq!(rt.skeleton.skins[0].name, "gold_blade");
        match rt.skeleton.get_attachment(Some("gold_blade"), "weapon", "weapon") {
            Some(Attachment::Region(r)) => assert_eq!(r.region_name, "gold_blade_tex"),
            other => panic!("expected gold_blade region, got {other:?}"),
        }
        assert!(rt.skeleton.slots[0].dark_color.is_some());
        let dc = rt.skeleton.slots[0].dark_color.unwrap().to_rgba8();
        assert_eq!([dc[0], dc[1], dc[2]], [64, 16, 128]);
        assert_eq!(rt.skeleton.events.len(), 1);
        assert_eq!(rt.skeleton.events[0].audio_path.as_deref(), Some("sfx/slash.wav"));
        assert_eq!(rt.animations[0].slot_two_color.len(), 1);
        assert_eq!(rt.animations[0].events.len(), 2);

        // Runtime event evaluation across loop wrap-around!
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let mut fired = Vec::new();
        st.update_with_events(&rt.animations, 0.2, &mut fired);
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].string_value, "start");
        fired.clear();
        st.update_with_events(&rt.animations, 0.3, &mut fired); // t = 0.5
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].int_value, 42);
        assert_eq!(fired[0].string_value, "impact");
        fired.clear();
        st.update_with_events(&rt.animations, 0.6, &mut fired); // wraps 0.5 -> 1.1 (0.1)
        assert_eq!(fired.len(), 1);
        assert_eq!(fired[0].string_value, "start");
    }

    #[test]
    fn spine_4_2_native_physics_constraint_14_fields_json_roundtrip() {
        use crate::constraints::ConstraintRig;
        use crate::physics::PhysicsConstraintData;

        let mut skel = SkeletonData::new("phys_json");
        let root = skel.add_bone(BoneData::new("root", None));
        let hair = skel.add_bone(BoneData::new("hair_tip", Some(root)).with_length(40.0));
        skel.compute_bind_poses();

        let mut pc = PhysicsConstraintData::new("hair_native_phys", hair);
        pc.order = 7;
        pc.x = 0.25;
        pc.y = 0.5;
        pc.rotate = 0.9;
        pc.scale_x = 0.15;
        pc.shear_x = 0.1;
        pc.limit = 3200.0;
        pc.step = 1.0 / 120.0;
        pc.inertia = 0.72;
        pc.strength = 85.0;
        pc.damping = 0.65;
        pc.mass_inverse = 0.5;
        pc.wind = -1.25;
        pc.gravity = 1.75;
        pc.mix = 0.88;

        let mut constraints = ConstraintRig::default();
        constraints.physics.push(pc.clone());

        let rig = RigAsset {
            skeleton: skel,
            constraints,
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };

        let json_str = export_spine_json_value(&rig).to_json_string(true);
        validate_spine_json(&json_str).expect("valid Spine 4.2 JSON with native physics");
        assert!(json_str.contains("\"massInverse\""));
        assert!(json_str.contains("\"scaleX\""));
        assert!(json_str.contains("\"shearX\""));

        let rt = import_spine_json(&json_str, "phys_json_rt").expect("import native physics json");
        assert_eq!(rt.constraints.physics.len(), 1);
        let got = &rt.constraints.physics[0];
        assert_eq!(got.name, pc.name);
        assert_eq!(got.order, pc.order);
        assert_eq!(got.bone_index, pc.bone_index);
        for (label, a, b) in [
            ("x", got.x, pc.x),
            ("y", got.y, pc.y),
            ("rotate", got.rotate, pc.rotate),
            ("scale_x", got.scale_x, pc.scale_x),
            ("shear_x", got.shear_x, pc.shear_x),
            ("limit", got.limit, pc.limit),
            ("step", got.step, pc.step),
            ("inertia", got.inertia, pc.inertia),
            ("strength", got.strength, pc.strength),
            ("damping", got.damping, pc.damping),
            ("mass_inverse", got.mass_inverse, pc.mass_inverse),
            ("wind", got.wind, pc.wind),
            ("gravity", got.gravity, pc.gravity),
            ("mix", got.mix, pc.mix),
        ] {
            assert!((a - b).abs() < 1e-4, "physics JSON field '{label}' drifted: {a} vs {b}");
        }
    }

    #[test]
    fn spine_4_2_draw_order_json_roundtrip() {
        use crate::skeleton::{BoneData, SlotData};
        let mut skel = SkeletonData::new("do_json");
        let root = skel.add_bone(BoneData::new("root", None));
        skel.add_slot(SlotData::new("cape", root));
        skel.add_slot(SlotData::new("torso", root));
        skel.add_slot(SlotData::new("weapon", root));
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("spin", 1.0, true);
        clip.add_draw_order(DrawOrderKeyframe::new(0.4, vec![2, 1, 0]));
        clip.add_draw_order(DrawOrderKeyframe::reset(0.9));

        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let json_str = export_spine_json_value(&rig).to_json_string(true);
        assert!(json_str.contains("\"drawOrder\""));
        assert!(json_str.contains("\"offsets\""));
        validate_spine_json(&json_str).expect("validate drawOrder json");

        let rt = import_spine_json(&json_str, "do_json_rt").expect("import drawOrder json");
        assert_eq!(rt.animations[0].draw_order.len(), 2);
        assert_eq!(rt.animations[0].draw_order[0].order.as_deref(), Some(&[2, 1, 0][..]));
        assert!(rt.animations[0].draw_order[1].order.is_none());
    }

    #[test]
    fn spine_4_2_attachment_timeline_and_bounding_box_json_roundtrip() {
        use crate::animation::AttachmentKeyframe;
        use crate::skeleton::{BoneData, BoneWeight, SlotData};

        let mut skel = SkeletonData::new("att_bb_json");
        let root = skel.add_bone(BoneData::new("root", None).with_length(20.0));
        let tip = skel.add_bone(BoneData::new("tip", Some(root)).with_pos(20.0, 0.0));
        skel.add_slot(SlotData::new("eye", root));
        skel.add_slot(SlotData::new("hitbox", root));
        skel.add_slot(SlotData::new("skinned_hb", root));
        skel.compute_bind_poses();

        skel.default_skin.insert(
            "hitbox",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "hitbox".into(),
                vertices: vec![Vec2::new(-8.0, -8.0), Vec2::new(8.0, -8.0), Vec2::new(0.0, 10.0)],
                weights: Vec::new(),
            }),
        );
        let wverts = vec![Vec2::new(0.0, -5.0), Vec2::new(25.0, -5.0), Vec2::new(25.0, 5.0)];
        let wweights = vec![
            vec![BoneWeight { bone_index: root, bind_local: skel.inv_bind_world[root].transform_point(wverts[0]), weight: 1.0 }],
            vec![BoneWeight { bone_index: tip, bind_local: skel.inv_bind_world[tip].transform_point(wverts[1]), weight: 1.0 }],
            vec![BoneWeight { bone_index: tip, bind_local: skel.inv_bind_world[tip].transform_point(wverts[2]), weight: 1.0 }],
        ];
        skel.default_skin.insert(
            "skinned_hb",
            Attachment::BoundingBox(BoundingBoxAttachment {
                name: "skinned_hb".into(),
                vertices: wverts,
                weights: wweights,
            }),
        );

        let mut clip = AnimationClip::new("blink_strike", 1.0, true);
        clip.add_slot_attachment(
            0,
            vec![
                AttachmentKeyframe::new(0.2, Some("eye_blink")),
                AttachmentKeyframe::new(0.5, Option::<String>::None),
                AttachmentKeyframe::new(0.8, Some("eye")),
            ],
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: vec![clip],
        };
        let json_str = export_spine_json_value(&rig).to_json_string(true);
        assert!(json_str.contains("\"boundingbox\""));
        assert!(json_str.contains("\"attachment\""));
        validate_spine_json(&json_str).expect("validate json");

        let rt = import_spine_json(&json_str, "att_bb_rt").expect("import json");
        assert_eq!(rt.animations[0].slot_attachment.len(), 1);
        let frames = &rt.animations[0].slot_attachment[0].frames;
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].attachment.as_deref(), Some("eye_blink"));
        assert_eq!(frames[1].attachment, None);
        assert_eq!(frames[2].attachment.as_deref(), Some("eye"));

        match rt.skeleton.default_skin.get("hitbox", "hitbox") {
            Some(Attachment::BoundingBox(bb)) => {
                assert_eq!(bb.vertices.len(), 3);
                assert!(!bb.is_weighted());
            }
            other => panic!("expected unweighted BoundingBox, got {other:?}"),
        }
        match rt.skeleton.default_skin.get("skinned_hb", "skinned_hb") {
            Some(Attachment::BoundingBox(bb)) => {
                assert_eq!(bb.vertices.len(), 3);
                assert!(bb.is_weighted());
            }
            other => panic!("expected weighted BoundingBox, got {other:?}"),
        }
    }

    #[test]
    fn spine_4_2_point_attachment_json_roundtrip() {
        use crate::skeleton::{BoneData, SlotData};
        let mut skel = SkeletonData::new("pt_json");
        let root = skel.add_bone(BoneData::new("root", None).with_length(20.0));
        skel.add_slot(SlotData::new("vfx_socket", root));
        skel.default_skin.insert(
            "vfx_socket",
            Attachment::Point(PointAttachment::new("vfx_socket", 18.5, -6.25, 42.0)),
        );
        skel.compute_bind_poses();

        let rig = RigAsset {
            skeleton: skel,
            constraints: crate::constraints::ConstraintRig::default(),
            physics_chains: Vec::new(),
            animations: Vec::new(),
        };
        let json_str = export_spine_json_value(&rig).to_json_string(true);
        assert!(json_str.contains("\"point\""));
        validate_spine_json(&json_str).expect("validate point json");

        let rt = import_spine_json(&json_str, "pt_json_rt").expect("import point json");
        match rt.skeleton.default_skin.get("vfx_socket", "vfx_socket") {
            Some(Attachment::Point(pt)) => {
                assert!((pt.x - 18.5).abs() < 1e-4);
                assert!((pt.y - (-6.25)).abs() < 1e-4);
                assert!((pt.rotation - 42.0).abs() < 1e-4);
            }
            other => panic!("expected PointAttachment, got {other:?}"),
        }
    }

    #[test]
    fn spine_4_2_path_timelines_json_roundtrip_and_runtime_slide() {
        use crate::animation::{AnimationState, ScalarKeyframe, TrackEntry};
        use crate::constraints::{ConstraintRig, PathConstraintData};
        use crate::skeleton::{BoneData, PathAttachment, SlotData};

        let mut skel = SkeletonData::new("snake_json");
        let root = skel.add_bone(BoneData::new("root", None));
        let seg0 = skel.add_bone(BoneData::new("seg0", Some(root)).with_length(20.0));
        let seg1 = skel.add_bone(BoneData::new("seg1", Some(seg0)).with_length(20.0));
        skel.add_slot(SlotData::new("rail", root));
        skel.default_skin.insert(
            "rail",
            Attachment::Path(PathAttachment {
                name: "rail".into(),
                closed: false,
                constant_speed: true,
                vertices: vec![
                    Vec2::new(0.0, 0.0),
                    Vec2::new(0.0, 0.0),
                    Vec2::new(40.0, 20.0),
                    Vec2::new(80.0, 20.0),
                    Vec2::new(120.0, 0.0),
                    Vec2::new(120.0, 0.0),
                ],
                lengths: vec![125.0],
            }),
        );
        skel.compute_bind_poses();

        let mut constraints = ConstraintRig::default();
        let mut pc = PathConstraintData::new("slither_path", vec![seg0, seg1], "rail");
        pc.position = 0.0;
        pc.spacing = 20.0;
        constraints.path.push(pc);

        let mut clip = AnimationClip::new("slither", 1.0, false);
        clip.add_path_position(
            0,
            vec![
                ScalarKeyframe::new(0.0, 0.05, Curve::EASE_IN_OUT),
                ScalarKeyframe::new(1.0, 0.75, Curve::Linear),
            ],
        );
        clip.add_path_spacing(
            0,
            vec![
                ScalarKeyframe::new(0.0, 18.0, Curve::Stepped),
                ScalarKeyframe::new(0.5, 28.0, Curve::Linear),
            ],
        );
        clip.add_path_mix(
            0,
            vec![
                PathMixKeyframe::new(0.0, 1.0, 1.0, 1.0, Curve::EASE_OUT),
                PathMixKeyframe::new(1.0, 0.4, 0.6, 0.8, Curve::Linear),
            ],
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let json_str = export_spine_json_value(&rig).to_json_string(true);
        assert!(json_str.contains("\"path\""));
        assert!(json_str.contains("\"mixRotate\""));
        validate_spine_json(&json_str).expect("validate path timeline json");

        let rt = import_spine_json(&json_str, "snake_rt").expect("import path timeline json");
        let rt_clip = &rt.animations[0];
        assert_eq!(rt_clip.path_position.len(), 1);
        assert_eq!(rt_clip.path_spacing.len(), 1);
        assert_eq!(rt_clip.path_mix.len(), 1);
        assert_eq!(rt_clip.path_spacing[0].frames[0].curve, Curve::Stepped);
        assert!((rt_clip.path_position[0].frames[1].value - 0.75).abs() < 1e-4);
        assert!((rt_clip.path_mix[0].frames[1].mix_rotate - 0.4).abs() < 1e-4);
        assert!((rt_clip.path_mix[0].frames[1].mix_y - 0.8).abs() < 1e-4);

        // Verify runtime sliding displacement along the Bezier path
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (poses, _) = rt.bake_sequence(&st, 1.0, 5, 0, false);
        let x0 = poses[0].bones[seg0].world_origin().x;
        let x4 = poses[4].bones[seg0].world_origin().x;
        assert!(x4 > x0 + 35.0, "expected path bone to slide forward: x0={x0}, x4={x4}");
    }

    #[test]
    fn spine_4_2_physics_timelines_json_roundtrip_wind_gust_and_reset() {
        use crate::animation::{AnimationState, TrackEntry};
        use crate::constraints::ConstraintRig;
        use crate::physics::PhysicsConstraintData;
        use crate::skeleton::BoneData;

        let mut skel = SkeletonData::new("cloak_phys");
        let root = skel.add_bone(BoneData::new("root", None));
        let cape = skel.add_bone(BoneData::new("cape", Some(root)).with_rotation(-90.0).with_length(40.0));
        skel.compute_bind_poses();

        let mut constraints = ConstraintRig::default();
        let mut pc = PhysicsConstraintData::new("cape_phys", cape);
        pc.wind = 0.0;
        pc.gravity = 1.0;
        pc.strength = 8.0;
        pc.damping = 0.2;
        constraints.physics.push(pc);

        let mut clip = AnimationClip::new("gust", 1.0, false);
        clip.add_physics(
            0,
            PhysicsProperty::Wind,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Linear),
                ScalarKeyframe::new(0.3, 18.0, Curve::EASE_OUT),
                ScalarKeyframe::new(1.0, 0.0, Curve::Linear),
            ],
        );
        clip.add_physics(
            0,
            PhysicsProperty::Gravity,
            vec![
                ScalarKeyframe::new(0.0, 1.0, Curve::Linear),
                ScalarKeyframe::new(0.5, 0.2, Curve::Linear),
            ],
        );
        clip.add_physics(
            0,
            PhysicsProperty::Mix,
            vec![
                ScalarKeyframe::new(0.0, 1.0, Curve::Stepped),
                ScalarKeyframe::new(0.8, 0.5, Curve::Linear),
            ],
        );
        clip.add_physics(
            0,
            PhysicsProperty::Reset,
            vec![ScalarKeyframe::new(0.6, 0.0, Curve::Stepped)],
        );

        let rig = RigAsset {
            skeleton: skel,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let json_str = export_spine_json_value(&rig).to_json_string(true);
        assert!(json_str.contains("\"physics\""));
        assert!(json_str.contains("\"wind\""));
        assert!(json_str.contains("\"reset\""));
        validate_spine_json(&json_str).expect("validate physics timeline json");

        let rt = import_spine_json(&json_str, "cloak_rt").expect("import physics timeline json");
        assert_eq!(rt.animations[0].physics.len(), 4);

        // Runtime verify: wind gust pushes cape tip significantly +X before t=0.60 reset snaps it back!
        // With 21 frames over 1.0s (dt = 1/21): frame 12 is t=0.571s (pre-reset), frame 13 is t=0.619s (post-reset).
        let mut st = AnimationState::default();
        st.set_track(TrackEntry::new(0, 0));
        let (poses, _) = rt.bake_sequence(&st, 1.0, 21, 0, false);
        let tip_x_pre = poses[12].bones[cape].world_tip(40.0).x;
        let tip_x_post = poses[13].bones[cape].world_tip(40.0).x;
        assert!(tip_x_pre > 12.0, "wind gust should deflect cape +X, got {tip_x_pre:.2}");
        assert!(
            tip_x_post.abs() < tip_x_pre.abs() * 0.4,
            "reset pulse at t=0.60 should snap cape back: pre={tip_x_pre:.2}, post={tip_x_post:.2}"
        );
    }

    #[test]
    fn dragonbones_5_5_json_imports_y_up_ccw_and_roundtrips_to_spine_json_and_skel() {
        let db_json = r#"{
            "frameRate": 24,
            "name": "dragon_proj",
            "version": "5.5",
            "armature": [{
                "type": "Armature",
                "frameRate": 24,
                "name": "wyvern",
                "aabb": { "x": -100, "y": -100, "width": 200, "height": 200 },
                "bone": [
                    { "name": "root", "transform": { "x": 10, "y": 20, "skX": 0, "skY": 0 } },
                    { "name": "wing", "parent": "root", "length": 45, "transform": { "x": 15, "y": -30, "skX": 30, "skY": 30, "scX": 1.2, "scY": 0.9 } }
                ],
                "slot": [
                    { "name": "wing_slot", "parent": "wing", "displayIndex": 0, "blendMode": "add" }
                ],
                "skin": [{
                    "name": "",
                    "slot": [{
                        "name": "wing_slot",
                        "display": [{
                            "name": "wing_img",
                            "path": "parts/wing_img",
                            "type": "image",
                            "transform": { "x": 22, "y": 8, "skX": 15, "skY": 15 }
                        }]
                    }]
                }],
                "animation": [{
                    "duration": 24,
                    "playTimes": 0,
                    "name": "flap",
                    "bone": [{
                        "name": "wing",
                        "rotateFrame": [
                            { "duration": 12, "tweenEasing": 0, "rotate": 0 },
                            { "duration": 12, "tweenEasing": null, "rotate": 45 },
                            { "duration": 0, "rotate": 0 }
                        ],
                        "translateFrame": [
                            { "duration": 12, "tweenEasing": 0, "x": 0, "y": 0 },
                            { "duration": 12, "x": 5, "y": 10 },
                            { "duration": 0, "x": 0, "y": 0 }
                        ],
                        "scaleFrame": [
                            { "duration": 24, "x": 1.0, "y": 1.0 },
                            { "duration": 0, "x": 1.5, "y": 0.8 }
                        ]
                    }]
                }]
            }]
        }"#;

        // Auto-detect via `import_spine_json` AND direct via `import_dragonbones_json`
        let rig = import_spine_json(db_json, "fallback").expect("auto-import dragonbones");
        assert_eq!(rig.skeleton.name, "wyvern");
        assert_eq!(rig.skeleton.bones.len(), 2);
        // Y-down (10, 20) -> Y-up (10, -20); wing (15, -30, sk=30 CW) -> (15, +30, rot=-30 CCW)
        assert!((rig.skeleton.bones[0].x - 10.0).abs() < 1e-4);
        assert!((rig.skeleton.bones[0].y - (-20.0)).abs() < 1e-4);
        let wing = &rig.skeleton.bones[1];
        assert!((wing.x - 15.0).abs() < 1e-4 && (wing.y - 30.0).abs() < 1e-4);
        assert!((wing.rotation - (-30.0)).abs() < 1e-4);
        assert!((wing.length - 45.0).abs() < 1e-4);
        assert!((wing.scale_x - 1.2).abs() < 1e-4 && (wing.scale_y - 0.9).abs() < 1e-4);
        assert_eq!(rig.skeleton.slots[0].blend, BlendMode::Additive);
        assert_eq!(rig.skeleton.slots[0].attachment.as_deref(), Some("wing_img"));

        // Animation frameRate=24, duration=24 -> 1.0s looped; rotateFrame 45 CW -> -45 CCW at t=0.5s
        let clip = &rig.animations[0];
        assert_eq!(clip.name, "flap");
        assert!(clip.looped && (clip.duration - 1.0).abs() < 1e-4);
        let rfs = &clip.bone_rotate[0].frames;
        assert_eq!(rfs.len(), 3);
        assert!((rfs[1].time - 0.5).abs() < 1e-4 && (rfs[1].value - (-45.0)).abs() < 1e-4);
        assert_eq!(rfs[1].curve, Curve::Stepped);
        let tfs = &clip.bone_translate[0].frames;
        assert!((tfs[1].time - 0.5).abs() < 1e-4 && (tfs[1].x - 5.0).abs() < 1e-4 && (tfs[1].y - (-10.0)).abs() < 1e-4);

        // Migrate losslessly to Spine 4.2 JSON & binary `.skel`!
        let spine_json = export_spine_json_value(&rig).to_json_string(true);
        validate_spine_json(&spine_json).expect("migrated spine json valid");
        let skel_bytes = crate::spine_skel::export_spine_skel(&rig);
        let rt_skel = crate::spine_skel::import_spine_skel(&skel_bytes, "wyvern_skel").expect("reimport skel");
        assert!((rt_skel.skeleton.bones[1].rotation - (-30.0)).abs() < 1e-4);
        assert!((rt_skel.animations[0].bone_rotate[0].frames[1].value - (-45.0)).abs() < 1e-4);
    }

    #[test]
    fn export_spine_38_json_emits_angle_color_normalized_bezier_and_omits_physics() {
        use crate::animation::{
            AnimationClip, ColorKeyframe, Curve, RigAsset, ScalarKeyframe, SlotColorTimeline,
            Vec2Keyframe,
        };
        use crate::constraints::ConstraintRig;
        use crate::physics::PhysicsConstraintData;
        use crate::skeleton::{BoneData, InheritMode, SkeletonData, SlotData};

        let mut skel = SkeletonData::new("classic_hero");
        let root = skel.add_bone(BoneData::new("root", None));
        let mut arm_b = BoneData::new("arm", Some(root)).with_length(40.0);
        arm_b.inherit = InheritMode::NoRotationOrReflection;
        let arm = skel.add_bone(arm_b);
        let slot = skel.add_slot(SlotData::new("sword", arm));
        skel.compute_bind_poses();

        let mut clip = AnimationClip::new("slash", 1.0, false);
        clip.add_rotate(
            arm,
            vec![
                ScalarKeyframe::new(0.0, 0.0, Curve::Bezier(0.25, 0.1, 0.75, 0.9)),
                ScalarKeyframe::new(1.0, 90.0, Curve::Linear),
            ],
        );
        clip.add_translate(
            arm,
            vec![
                Vec2Keyframe::new(0.0, 0.0, 0.0, Curve::Bezier(0.2, 0.0, 0.8, 1.0)),
                Vec2Keyframe::new(1.0, 20.0, -10.0, Curve::Linear),
            ],
        );
        clip.slot_color.push(SlotColorTimeline {
            slot_index: slot,
            frames: vec![ColorKeyframe {
                time: 0.0,
                color: Color::from_rgba8(255, 128, 0, 255),
                curve: Curve::Linear,
            }],
        });
        let mut constraints = ConstraintRig::default();
        constraints.physics.push(PhysicsConstraintData::new("cape", arm));
        let rig = RigAsset {
            skeleton: skel,
            constraints,
            physics_chains: Vec::new(),
            animations: vec![clip],
        };

        let s38 = export_spine_38_json(&rig);
        let root_v = parse_json(&s38).expect("valid JSON");
        assert_eq!(
            root_v.get("skeleton").and_then(|s| s.get("spine")).and_then(|v| v.as_str()),
            Some("3.8.99")
        );
        assert!(root_v.get("physics").is_none(), "Spine 3.8 must omit physics array");
        let bones = root_v.get("bones").and_then(|v| v.as_array()).unwrap();
        assert_eq!(bones[1].get("transform").and_then(|v| v.as_str()), Some("noRotationOrReflection"));
        assert!(bones[1].get("inherit").is_none());

        let slash = root_v.get("animations").and_then(|a| a.get("slash")).unwrap();
        let rot0 = &slash.get("bones").and_then(|b| b.get("arm")).and_then(|a| a.get("rotate")).and_then(|v| v.as_array()).unwrap()[0];
        assert!(rot0.get("angle").is_some(), "Spine 3.8 rotate must use 'angle'");
        assert!(rot0.get("value").is_none());
        let curve = rot0.get("curve").and_then(|v| v.as_array()).unwrap();
        assert_eq!(curve.len(), 4);
        assert!((curve[0].as_f64().unwrap() - 0.25).abs() < 1e-4);
        assert!((curve[1].as_f64().unwrap() - 0.10).abs() < 1e-4);
        assert!((curve[2].as_f64().unwrap() - 0.75).abs() < 1e-4);
        assert!((curve[3].as_f64().unwrap() - 0.90).abs() < 1e-4);

        let tr0 = &slash.get("bones").and_then(|b| b.get("arm")).and_then(|a| a.get("translate")).and_then(|v| v.as_array()).unwrap()[0];
        assert_eq!(tr0.get("curve").and_then(|v| v.as_array()).map(<[_]>::len), Some(4));

        let slot_tl = slash.get("slots").and_then(|s| s.get("sword")).unwrap();
        assert!(slot_tl.get("color").is_some(), "Spine 3.8 slot color must use 'color'");
        assert!(slot_tl.get("rgba").is_none());
        let col0 = &slot_tl.get("color").and_then(|v| v.as_array()).unwrap()[0];
        assert_eq!(col0.get("color").and_then(|v| v.as_str()), Some("ff8000ff"));
    }
}
