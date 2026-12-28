//! The camera's view distance and the far-plane fog that hides its clip
//! (`engine/view_distance.py`): GPU-free state the 3D view's renderer reads
//! and the console's `r_viewdistance` / `r_fog*` / `ambient` commands write.
//!
//! The fog always reaches full opacity before the clip ([`ViewDistance::resolve`]),
//! so pulling the view distance in never makes geometry pop. The world's
//! own horizon (`limit`: in Play, Big World's activation radius) pulls the
//! clip in further, so the fog hides where the loaded cells end.
//!
//! Nothing is drawn past [`ViewDistance::far_plane`], at any angle: the
//! renderer skips what lies wholly beyond it and cuts off the rest (Python
//! clips at its flat far plane, which is farther at the view's edges).

/// `DEFAULT_VIEW_DISTANCE`.
pub const DEFAULT_VIEW_DISTANCE: f64 = 4096.0;
/// `MIN_VIEW_DISTANCE`, `MAX_VIEW_DISTANCE`.
pub const MIN_VIEW_DISTANCE: f64 = 500.0;
pub const MAX_VIEW_DISTANCE: f64 = 20000.0;
/// `AUTO_FOG_START_FRAC`, `AUTO_FOG_END_FRAC`, `MAX_FOG_END_FRAC`.
pub const AUTO_FOG_START_FRAC: f64 = 0.60;
pub const AUTO_FOG_END_FRAC: f64 = 0.92;
pub const MAX_FOG_END_FRAC: f64 = 0.98;
/// `MIN_FOG_BAND`.
pub const MIN_FOG_BAND: f64 = 1.0;
/// `DEFAULT_FOG_COLOR`.
pub const DEFAULT_FOG_COLOR: [f64; 3] = [0.10, 0.10, 0.15];
/// `DEFAULT_FOG_DENSITY`.
pub const DEFAULT_FOG_DENSITY: f64 = 0.0;

/// `_clamp`: NaN is `low`.
fn clamp(value: f64, low: f64, high: f64) -> f64 {
    if value.is_nan() {
        return low;
    }
    if value < low {
        low
    } else if value > high {
        high
    } else {
        value
    }
}

/// `clamp_color`: each channel in 0..1.
pub fn clamp_color(c: [f64; 3]) -> [f64; 3] {
    c.map(|v| clamp(v, 0.0, 1.0))
}

/// `ViewDistance`.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewDistance {
    distance: f64,
    pub fog_enabled: bool,
    /// `limit`: how far the world itself is there to be seen.
    limit: Option<f64>,
    fog_start: Option<f64>,
    fog_end: Option<f64>,
    fog_density: f64,
    fog_color: [f64; 3],
    /// The console's ambient light, if it set one: it goes before the map's.
    ambient: Option<[f64; 3]>,
    map_ambient: [f64; 3],
}

impl Default for ViewDistance {
    fn default() -> Self {
        Self::new(DEFAULT_VIEW_DISTANCE)
    }
}

impl ViewDistance {
    /// `ViewDistance(distance)`.
    pub fn new(distance: f64) -> Self {
        ViewDistance {
            distance: clamp(distance, MIN_VIEW_DISTANCE, MAX_VIEW_DISTANCE),
            fog_enabled: true,
            limit: None,
            fog_start: None,
            fog_end: None,
            fog_density: DEFAULT_FOG_DENSITY,
            fog_color: DEFAULT_FOG_COLOR,
            ambient: None,
            map_ambient: [0.0; 3],
        }
    }

    /// `distance`: the requested render distance.
    pub fn distance(&self) -> f64 {
        self.distance
    }

    /// `distance = value`: clamped; NaN keeps the current one.
    pub fn set_distance(&mut self, value: f64) {
        if value.is_nan() {
            return;
        }
        self.distance = clamp(value, MIN_VIEW_DISTANCE, MAX_VIEW_DISTANCE);
    }

    pub fn limit(&self) -> Option<f64> {
        self.limit
    }

    /// `limit = value` (`None`, or a radius that is no radius: unbounded).
    pub fn set_limit(&mut self, value: Option<f64>) {
        self.limit = value.filter(|v| *v > 0.0);
    }

    /// `effective_distance`: the distance, or where the fog is opaque by
    /// the limit (without fog, the limit) when that is nearer.
    pub fn effective_distance(&self) -> f64 {
        match self.limit {
            None => self.distance,
            Some(l) if self.fog_enabled => self.distance.min(l / AUTO_FOG_END_FRAC),
            Some(l) => self.distance.min(l),
        }
    }

    /// `far_plane`: the projection's far plane, the effective distance.
    pub fn far_plane(&self) -> f64 {
        self.effective_distance()
    }

    pub fn fog_start(&self) -> Option<f64> {
        self.fog_start
    }
    /// `fog_start = value` (`None`: track the view distance again).
    pub fn set_fog_start(&mut self, value: Option<f64>) {
        self.fog_start = value.map(|v| v.max(0.0));
    }
    pub fn fog_end(&self) -> Option<f64> {
        self.fog_end
    }
    /// `fog_end = value`.
    pub fn set_fog_end(&mut self, value: Option<f64>) {
        self.fog_end = value.map(|v| v.max(0.0));
    }
    pub fn fog_density(&self) -> f64 {
        self.fog_density
    }
    /// `fog_density = value` (`max(0.0, value)`: NaN is 0).
    pub fn set_fog_density(&mut self, value: f64) {
        self.fog_density = value.max(0.0);
    }
    pub fn fog_color(&self) -> [f64; 3] {
        self.fog_color
    }
    pub fn set_fog_color(&mut self, c: [f64; 3]) {
        self.fog_color = clamp_color(c);
    }
    /// The ambient light there is: the console's, else the map's.
    pub fn ambient(&self) -> [f64; 3] {
        self.ambient.unwrap_or(self.map_ambient)
    }
    /// The console's alone (`None`: it set none).
    pub fn asked_ambient(&self) -> Option<[f64; 3]> {
        self.ambient
    }
    pub fn set_ambient(&mut self, c: Option<[f64; 3]>) {
        self.ambient = c.map(clamp_color);
    }
    /// The open map's (`HdSky::ambient_light`): below 0 it takes away what
    /// each shader adds by itself. Whether that changed what is seen.
    pub fn set_map_ambient(&mut self, c: [f64; 3]) -> bool {
        let was = self.ambient();
        self.map_ambient = c.map(|v| clamp(v, -fio_sim::hd_sky::OWN_AMBIENT, 1.0));
        self.ambient() != was
    }
    /// `set_ambient_level(level)`: a neutral grey.
    pub fn set_ambient_level(&mut self, level: f64) {
        let l = clamp(level, 0.0, 1.0);
        self.ambient = Some([l; 3]);
    }

    /// `visual_horizon`: past it there is nothing to see, the fog being
    /// opaque (without fog, the far plane).
    pub fn visual_horizon(&self) -> f64 {
        if self.fog_enabled {
            self.resolve().1
        } else {
            self.far_plane()
        }
    }

    /// `resolve()`: the `(start, end)` the shaders use. The end never passes
    /// 98% of the view distance, nor the limit, and the start stays a unit
    /// short of it.
    pub fn resolve(&self) -> (f64, f64) {
        let far = self.effective_distance();
        let ceiling = (far * MAX_FOG_END_FRAC).min(self.limit.unwrap_or(f64::INFINITY));
        let end = self.fog_end.unwrap_or(far * AUTO_FOG_END_FRAC);
        let end = clamp(end, MIN_FOG_BAND, MIN_FOG_BAND.max(ceiling));
        let start = self.fog_start.unwrap_or(far * AUTO_FOG_START_FRAC);
        let start = clamp(start, 0.0, end - MIN_FOG_BAND);
        (start, end)
    }

    /// `fog_factor(dist)`: the 0..1 blend at `dist` (what the shaders do).
    pub fn fog_factor(&self, dist: f64) -> f64 {
        if !self.fog_enabled {
            return 0.0;
        }
        let (start, end) = self.resolve();
        if dist <= start {
            return 0.0;
        }
        if dist >= end {
            return 1.0;
        }
        let linear = (dist - start) / (end - start);
        if self.fog_density > 0.0 {
            let d = self.fog_density * (dist - start);
            let exponential = 1.0 - (-d * d).exp();
            return clamp(linear.max(exponential), 0.0, 1.0);
        }
        linear
    }

    /// `describe()`: `r_list`'s rows.
    pub fn describe(&self) -> Vec<(&'static str, String)> {
        let (start, end) = self.resolve();
        let auto_s = if self.fog_start.is_some() { "" } else { " (auto)" };
        let auto_e = if self.fog_end.is_some() { "" } else { " (auto)" };
        let [r, g, b] = self.fog_color;
        let [ar, ag, ab] = self.ambient();
        let mut rows = vec![("View Distance", format!("{:.0}", self.distance))];
        if let Some(limit) = self.limit {
            rows.push(("View Limit", format!("{limit:.0} (effective {:.0})", self.effective_distance())));
        }
        rows.extend([
            ("Distance Fog", if self.fog_enabled { "ON" } else { "OFF" }.into()),
            ("Fog Start", format!("{start:.0}{auto_s}")),
            ("Fog End", format!("{end:.0}{auto_e}")),
            ("Fog Density", format!("{:.4}", self.fog_density)),
            ("Fog Colour", format!("[{r:.2}, {g:.2}, {b:.2}]")),
            ("Ambient Light", format!("[{ar:.2}, {ag:.2}, {ab:.2}]")),
        ]);
        rows
    }

    /// What the 3D view's shader takes: the far plane, the fog band
    /// `[start, end, density, on]`, its colour and the ambient light.
    pub fn uniform(&self) -> FogUniform {
        let (start, end) = self.resolve();
        FogUniform {
            far: self.far_plane() as f32,
            fog: [start as f32, end as f32, self.fog_density as f32, if self.fog_enabled { 1.0 } else { 0.0 }],
            color: self.fog_color.map(|c| c as f32),
            ambient: self.ambient().map(|c| c as f32),
        }
    }
}

/// The renderer's copy of a [`ViewDistance`] (see [`ViewDistance::uniform`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogUniform {
    pub far: f32,
    pub fog: [f32; 4],
    pub color: [f32; 3],
    pub ambient: [f32; 3],
}

impl FogUniform {
    /// Times `gain`, for Classic's picture of a map with more brightness.
    pub fn brighter(self, gain: f32) -> FogUniform {
        if gain == 1.0 {
            return self;
        }
        let own = fio_sim::hd_sky::OWN_AMBIENT as f32;
        FogUniform {
            color: self.color.map(|c| (c * gain).min(1.0)),
            ambient: self.ambient.map(|a| (own + a) * gain - own),
            ..self
        }
    }
}

impl Default for FogUniform {
    fn default() -> Self {
        ViewDistance::default().uniform()
    }
}

/// `_parse_color(parts)`: three numbers as 0..1 RGB; any above 1 means
/// 0-255 bytes. `None` unless exactly three numbers.
pub fn parse_color(parts: &[&str]) -> Option<[f64; 3]> {
    let vals: Vec<f64> = parts.iter().map(|p| fio_logic::pystr::py_float_parse(p)).collect::<Option<_>>()?;
    let mut vals = <[f64; 3]>::try_from(vals).ok()?;
    // Python's `max` keeps the first of incomparable values (NaN).
    let max = vals.iter().skip(1).fold(vals[0], |m, &v| if v > m { v } else { m });
    if max > 1.0 {
        vals = vals.map(|v| v / 255.0);
    }
    // `max(0.0, min(1.0, v))`, NaN included.
    Some(vals.map(|v| {
        let lo = if v < 1.0 { v } else { 1.0 };
        if lo > 0.0 { lo } else { 0.0 }
    }))
}

/// `_parse_switch(arg)`: on/off and their synonyms; `None` for anything
/// else (a toggle).
pub fn parse_switch(arg: &str) -> Option<bool> {
    match arg.trim().to_lowercase().as_str() {
        "on" | "1" | "true" | "yes" | "enable" | "enabled" => Some(true),
        "off" | "0" | "false" | "no" | "disable" | "disabled" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fog_is_opaque_before_the_clip_whatever_is_asked() {
        let mut vd = ViewDistance::default();
        assert_eq!(vd.resolve(), (4096.0 * 0.6, 4096.0 * 0.92));
        vd.set_fog_end(Some(1e9));
        assert_eq!(vd.resolve().1, 4096.0 * 0.98);
        vd.set_fog_start(Some(1e9));
        assert_eq!(vd.resolve().0, 4096.0 * 0.98 - 1.0);
        assert_eq!(vd.fog_factor(4096.0 * 0.98), 1.0);
        vd.set_distance(1.0);
        assert_eq!(vd.distance(), MIN_VIEW_DISTANCE);
        vd.set_distance(f64::NAN);
        assert_eq!(vd.distance(), MIN_VIEW_DISTANCE);
        vd.fog_enabled = false;
        assert_eq!(vd.fog_factor(10_000.0), 0.0);
    }

    /// Big World: the fog is opaque where the loaded cells end.
    #[test]
    fn the_worlds_own_horizon_pulls_the_view_in_and_lets_it_go_again() {
        let mut vd = ViewDistance::default();
        vd.set_limit(Some(1840.0));
        assert_eq!(vd.distance(), 4096.0);
        assert_eq!(vd.far_plane(), 2000.0);
        assert_eq!(vd.resolve().1, 1840.0);
        // A fog end of the mapper's own is held to it too.
        vd.set_fog_end(Some(1950.0));
        assert_eq!((vd.resolve().1, vd.visual_horizon()), (1840.0, 1840.0));
        vd.set_fog_end(None);
        vd.fog_enabled = false;
        assert_eq!((vd.far_plane(), vd.visual_horizon()), (1840.0, 1840.0));
        assert_eq!(vd.describe()[1], ("View Limit", "1840 (effective 1840)".to_string()));
        // A nearer view distance still rules; no radius bounds nothing.
        vd.set_distance(1000.0);
        assert_eq!(vd.far_plane(), 1000.0);
        for none in [None, Some(0.0), Some(-5.0), Some(f64::NAN)] {
            vd.set_limit(none);
            assert_eq!(vd.limit(), None);
        }
    }

    /// The map's ambient light shows until the console says otherwise, and
    /// again once it no longer does.
    #[test]
    fn the_consoles_ambient_light_goes_before_the_maps() {
        let mut vd = ViewDistance::default();
        let plain = vd.uniform();
        assert!(!vd.set_map_ambient([0.0; 3]));
        assert_eq!(vd.uniform(), plain);
        assert_eq!(plain.brighter(1.0), plain);
        assert!(vd.set_map_ambient([0.2, 0.1, -0.3]));
        assert_eq!(vd.ambient(), [0.2, 0.1, -0.1]);
        vd.set_ambient_level(0.5);
        assert!(!vd.set_map_ambient([0.3; 3]));
        assert_eq!(vd.ambient(), [0.5; 3]);
        vd.set_ambient(None);
        assert_eq!(vd.ambient(), [0.3; 3]);
        // Twice as bright: the shaders' own 0.1 as well.
        let twice = vd.uniform().brighter(2.0);
        assert!((twice.ambient[0] - 0.7).abs() < 1e-6 && twice.fog == plain.fog);
        assert!((twice.color[2] - 0.3).abs() < 1e-6);
    }

    #[test]
    fn colours_read_as_bytes_or_fractions_and_describe_as_python() {
        assert_eq!(parse_color(&["255", "0", "51"]), Some([1.0, 0.0, 0.2]));
        assert_eq!(parse_color(&["0.5", "1", "0"]), Some([0.5, 1.0, 0.0]));
        assert_eq!(parse_color(&["1", "2"]), None);
        assert_eq!(parse_color(&["x", "2", "3"]), None);
        let mut vd = ViewDistance::default();
        vd.set_fog_end(Some(3000.0));
        vd.set_ambient_level(0.25);
        let rows: Vec<String> = vd.describe().iter().map(|(k, v)| format!("{k}: {v}")).collect();
        assert_eq!(
            rows,
            [
                "View Distance: 4096",
                "Distance Fog: ON",
                "Fog Start: 2458 (auto)",
                "Fog End: 3000",
                "Fog Density: 0.0000",
                "Fog Colour: [0.10, 0.10, 0.15]",
                "Ambient Light: [0.25, 0.25, 0.25]",
            ]
        );
        assert_eq!(parse_switch(" Enabled "), Some(true));
        assert_eq!(parse_switch("toggle"), None);
    }
}
