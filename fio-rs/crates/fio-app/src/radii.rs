//! The reaches the 2D views draw as circles (`View2D.draw_things`): a
//! light's, speaker's, probe's or path node's while its Show Radius is on,
//! and the panel's eyes (a monster's hearing, a blast).

use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::forms;
use crate::props::token;

#[derive(Clone, Debug, PartialEq)]
pub struct Reach {
    pub thing: Handle,
    pub pos: [f64; 3],
    /// World units.
    pub radius: f64,
    pub fill: [u8; 4],
    pub line: [u8; 4],
    pub dashed: bool,
    /// Beside its right-hand edge, in this colour.
    pub label: Option<(String, [u8; 3])>,
}

/// A Light's `get_show_radius`: old maps hold "True" and "False".
fn shows(p: &Map) -> bool {
    match p.get("show_radius") {
        Some(Value::Str(s)) => s.eq_ignore_ascii_case("true"),
        v => v.is_some_and(Value::truthy),
    }
}

fn hidden(p: &Map) -> bool {
    p.get("hidden").is_some_and(Value::truthy)
}

fn colour(p: &Map, default: [i64; 3]) -> [u8; 3] {
    let c = match p.get("colour").and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => [0, 1, 2].map(|k| a[k].as_f64().unwrap_or(0.0)),
        Some(_) => [255.0; 3],
        None => default.map(|c| c as f64),
    };
    let scale = if c.iter().copied().fold(0.0, f64::max) > 1.0 { 1.0 } else { 255.0 };
    c.map(|v| (v * scale).clamp(0.0, 255.0) as u8)
}

/// Every reach that is switched on in the map.
pub fn shown(world: &World) -> Vec<Reach> {
    let t = &world.things;
    let mut out = Vec::new();
    for r in 0..t.len() {
        let p = &t.props[r];
        if !p.contains_key("show_radius") || !shows(p) || hidden(p) {
            continue;
        }
        let kind = token(&t.kind[r]);
        let (default, least) = match kind.as_str() {
            "light" => ([255, 255, 255], 0.0),
            "speaker" => ([255, 255, 0], 0.0),
            "reflectionprobe" => ([120, 200, 255], 16.0),
            "pathnode" | "deathmatchnode" => {
                let radius = forms::number(p, "radius", 256.0);
                let affects = match forms::text_of(p, "affects_type", "both").trim().to_lowercase() {
                    _ if kind != "pathnode" => "ground".into(),
                    a if ["ground", "flying", "both"].contains(&a.as_str()) => a,
                    _ => "both".to_string(),
                };
                out.push(Reach {
                    thing: t.handle(r),
                    pos: t.pos[r].to_array(),
                    radius,
                    fill: [38, 166, 154, 30],
                    line: [38, 166, 154, 220],
                    dashed: true,
                    label: Some((format!("{} u  [{affects}]", radius as i64), [77, 208, 196])),
                });
                continue;
            }
            _ => continue,
        };
        let [red, g, b] = colour(p, default);
        // `QColor.darker(120)`.
        let dark = |c: u8| (f64::from(c) / 1.2).round() as u8;
        out.push(Reach {
            thing: t.handle(r),
            pos: t.pos[r].to_array(),
            radius: forms::number(p, "radius", 512.0).max(least),
            fill: [red, g, b, 60],
            line: [dark(red), dark(g), dark(b), 60],
            dashed: false,
            label: None,
        });
    }
    out
}

/// What the panel's eye shows of `thing`: a monster's hearing, else its
/// blast (an Effect's, or an explosive Prop's).
pub fn eyed(world: &World, thing: Handle) -> Option<Reach> {
    let t = &world.things;
    let r = t.row(thing)?;
    let p = &t.props[r];
    let reach = |radius: f64, fill, line, text| Reach {
        thing,
        pos: t.pos[r].to_array(),
        radius,
        fill,
        line,
        dashed: true,
        label: Some((format!("{} u", radius as i64), text)),
    };
    match token(&t.kind[r]).as_str() {
        "monster" | "deathmatchbot" => {
            Some(reach(forms::number(p, "sight", 300.0), [255, 80, 40, 25], [255, 100, 40, 200], [255, 140, 80]))
        }
        kind if kind == "effect" || p.get("explosive").is_some_and(Value::truthy) => {
            Some(reach(forms::number(p, "explosion_radius", 192.0), [204, 85, 0, 40], [204, 85, 0, 220], [204, 85, 0]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reach_is_drawn_where_its_box_is_ticked() {
        let doc = fio_json::parse(
            r#"{"version":5,"brushes":[],"things":[
            {"type":"light","pos":[1,2,3],"properties":{"show_radius":"True","radius":64,"colour":[1.0,0.5,0.0]}},
            {"type":"light","pos":[0,0,0],"properties":{"show_radius":"False"}},
            {"type":"path_node","pos":[0,0,0],"properties":{"show_radius":true,"radius":100.0,"affects_type":"odd"}},
            {"type":"monster","pos":[0,0,0],"properties":{"sight":80}},
            {"type":"prop","pos":[0,0,0],"properties":{"model_path":"x"}}]}"#,
        )
        .unwrap();
        let w = crate::mapview::load_doc(&doc).unwrap();
        let on = shown(&w);
        assert_eq!(on.len(), 2);
        assert_eq!((on[0].radius, on[0].fill, on[0].dashed), (64.0, [255, 127, 0, 60], false));
        assert_eq!(on[1].label.as_ref().unwrap().0, "100 u  [both]");
        assert_eq!(eyed(&w, w.things.handle(3)).unwrap().label.unwrap().0, "80 u");
        assert_eq!(eyed(&w, w.things.handle(4)), None);
    }
}
