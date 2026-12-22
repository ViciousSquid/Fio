//! Maps more than one test plays.

use fio_json::Value;

pub const A: &str = "00000000-0000-4000-8000-0000000000";

/// A room with one of everything a save has to put back.
pub fn everything() -> Value {
    let brush = |n: &str, id: &str, pos: &str, size: &str, more: &str| {
        format!(r#"{{"name":"{n}","id":"{A}{id}","pos":{pos},"size":{size}{more}}}"#)
    };
    let thing = |kind: &str, n: &str, id: &str, pos: &str, props: &str, io: &str| {
        format!(
            r#"{{"type":"{kind}","pos":{pos},"properties":{{"type":"{kind}","name":"{n}","id":"{A}{id}"{props}}},"io_connections":[{io}]}}"#
        )
    };
    let wire = |output: &str,
                target: &str,
                input: &str,
                parameter: &str,
                delay: f64,
                once: bool| {
        format!(
            r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":{delay:?},"fire_once":{once}}}"#
        )
    };
    let zone = format!(
        r#","is_trigger":true,"trigger_type":"Multiple","io_connections":[{}]"#,
        wire("OnTrigger", "Zone_Lamp", "Toggle", "", 0.0, false)
    );
    let once = format!(
        r#","is_trigger":true,"trigger_type":"Once","io_connections":[{}]"#,
        wire("OnTrigger", "Once_Lamp", "Toggle", "", 0.0, false)
    );
    let brushes = [
        brush("floor", "01", "[0,-16,0]", "[4096,32,4096]", ""),
        brush(
            "Door",
            "02",
            "[600,64,0]",
            "[16,128,128]",
            r#","is_door":true,"speed":20,"distance":120,"open_time":2.0"#,
        ),
        brush(
            "Swing",
            "03",
            "[600,64,400]",
            "[16,128,128]",
            r#","is_door":true,"door_mode":"swing","door_speed":20"#,
        ),
        brush(
            "Lift",
            "04",
            "[-600,16,0]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"speed":30,"distance":160"#,
        ),
        brush(
            "Tram",
            "05",
            "[-600,16,400]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"speed":80,"path_target":"N1""#,
        ),
        brush(
            "Spinner",
            "06",
            "[-600,16,-400]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"rotate":true,"speed":35"#,
        ),
        brush("Zone", "07", "[0,64,0]", "[512,256,512]", &zone),
        brush("Once_Zone", "08", "[0,64,0]", "[400,256,400]", &once),
        brush("Wall", "09", "[0,64,900]", "[128,128,16]", ""),
        brush(
            "Pull",
            "10",
            "[1200,256,1200]",
            "[512,512,512]",
            r#","is_gravity_volume":true,"gravity_direction":"east","gravity_blend_time":0.5"#,
        ),
        brush("Pull_Wall", "11", "[1472,256,1200]", "[32,512,512]", ""),
    ];
    let drum =
        r#","render_mode":"model","model_path":"Oil_Drum.obj","gravity":false,"no_collision":true"#;
    let things = [
        thing(
            "playerstart",
            "Start",
            "20",
            "[0,40,0]",
            r#","angle":0"#,
            "",
        ),
        thing(
            "logic_timer",
            "Clock",
            "21",
            "[0,300,0]",
            r#","interval":0.7,"timer_enabled":true,"start_on":true"#,
            &[
                wire("OnTimer", "Late_Lamp", "Toggle", "", 1.5, false),
                wire("OnTimer", "First_Lamp", "Toggle", "", 0.0, true),
                wire("OnTimer", "Store", "Increment", "count,1", 0.0, false),
            ]
            .join(","),
        ),
        thing(
            "light",
            "Late_Lamp",
            "22",
            "[100,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "First_Lamp",
            "23",
            "[200,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Zone_Lamp",
            "24",
            "[300,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Once_Lamp",
            "25",
            "[400,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Fader",
            "26",
            "[500,200,0]",
            r#","intensity":2.0"#,
            "",
        ),
        thing(
            "light",
            "Gate_Lamp",
            "27",
            "[500,200,100]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "logic_gate",
            "Gate",
            "28",
            "[0,300,50]",
            r#","logic_type":"AND""#,
            &[
                wire("OnTrue", "Gate_Lamp", "TurnOn", "", 0.0, false),
                wire("OnUnused", "Gate", "Trigger", "a", 0.0, false),
            ]
            .join(","),
        ),
        thing(
            "logic_state",
            "Store",
            "29",
            "[0,300,100]",
            r#","store_name":"tally""#,
            "",
        ),
        thing(
            "path_node",
            "N1",
            "30",
            "[-600,16,400]",
            r#","next_node":"N2","wait_time":0.5"#,
            "",
        ),
        thing(
            "path_node",
            "N2",
            "31",
            "[-600,116,600]",
            r#","next_node":"N1","wait_time":0.5"#,
            "",
        ),
        thing(
            "prop",
            "Valve",
            "32",
            "[0,40,600]",
            &format!(
                r#"{drum},"rotate_axis":"y","rotate_enabled":true,"rotate_autostart":true,"rotate_speed":50"#
            ),
            "",
        ),
        thing(
            "prop_physics",
            "Barrel",
            "33",
            "[-900,0,900]",
            &format!(r#"{drum},"explosive":true,"explosive_health":20,"burn_time":4.0,"debris":0"#),
            "",
        ),
        thing(
            "prop_physics",
            "Burnt",
            "34",
            "[-900,0,-900]",
            &format!(
                r#"{drum},"explosive":true,"explosive_health":20,"burn_time":0.5,"debris":0,"wreck":"husk""#
            ),
            "",
        ),
        thing(
            "prop_physics",
            "Shells",
            "35",
            "[0,48,4]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"ammo","collect_value":9,"collect_respawns":true,"collect_respawn_time":6.0"#,
            "",
        ),
        thing(
            "prop_physics",
            "Shotgun",
            "36",
            "[0,48,6]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"item","collect_item":"gun2""#,
            "",
        ),
        thing(
            "prop_physics",
            "Card",
            "37",
            "[0,48,-4]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"key","collect_key_name":"red""#,
            "",
        ),
        thing(
            "monster",
            "Guard",
            "38",
            "[-300,96,1000]",
            r#","awake":true,"damage":3,"health":400"#,
            "",
        ),
        thing(
            "monster",
            "Walker",
            "39",
            "[900,96,-900]",
            r#","patrol":true,"patrol_target":"P1","patrol_mode":"loop","sight":50"#,
            "",
        ),
        thing(
            "path_node",
            "P1",
            "40",
            "[900,64,-600]",
            r#","next_node":"P2","wait_time":0.4"#,
            "",
        ),
        thing(
            "path_node",
            "P2",
            "41",
            "[600,64,-900]",
            r#","next_node":"P1""#,
            "",
        ),
        thing(
            "monster",
            "Faller",
            "42",
            "[1100,256,1200]",
            r#","awake":false,"wake_on_sight":false"#,
            "",
        ),
    ];
    let text = format!(
        r#"{{"mass_unit":"kg","brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    fio_json::parse(&text).expect("json")
}
