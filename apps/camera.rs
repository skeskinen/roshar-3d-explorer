//! Camera arguments shared by the interactive explorer and the headless renderer.

use glam::DVec3;
use roshar_render::View;

#[derive(clap::Args, Debug)]
pub struct Camera {
    /// Start at the explorer's X,Y,Z coordinates in world metres.
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true, value_parser = parse_eye)]
    eye: Option<DVec3>,

    /// Camera yaw in degrees (0 = east, 90 = north).
    #[arg(long, allow_hyphen_values = true, requires = "eye", value_parser = degrees)]
    yaw: Option<f32>,

    /// Compass heading shown as HDG in the explorer (0 = north, 90 = east).
    #[arg(long, conflicts_with = "yaw", requires = "eye", value_parser = degrees)]
    heading: Option<f32>,

    /// Camera pitch in degrees (-90 = straight down, 0 = horizon).
    #[arg(long, allow_hyphen_values = true, requires = "eye", value_parser = degrees)]
    pitch: Option<f32>,

    /// Vertical field of view in degrees for a custom camera.
    #[arg(long, requires = "eye", value_parser = field_of_view)]
    fov: Option<f32>,
}

fn parse_eye(s: &str) -> Result<DVec3, String> {
    let v = s
        .split(',')
        .map(|x| x.trim().parse::<f64>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| format!("invalid coordinates '{s}'"))?;
    match v[..] {
        [x, y, z] if x.is_finite() && y.is_finite() && z.is_finite() => Ok(DVec3::new(x, y, z)),
        _ => Err("expected three finite coordinates X,Y,Z in metres".into()),
    }
}

fn degrees(s: &str) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("expected a finite angle in degrees, got '{s}'"))
}

fn field_of_view(s: &str) -> Result<f32, String> {
    let v = degrees(s)?;
    if v > 0.0 && v < 180.0 {
        Ok(v)
    } else {
        Err("field of view must be between 0 and 180 degrees".into())
    }
}

impl Camera {
    pub fn view(&self, aspect: f32, time: f32) -> Option<View> {
        let eye = self.eye?;
        let yaw = self
            .heading
            .map_or_else(|| self.yaw.unwrap_or_default(), |h| 90.0 - h);
        Some(View {
            eye,
            yaw: yaw.to_radians(),
            pitch: self.pitch.unwrap_or(-15.0).to_radians(),
            fov: self.fov.unwrap_or(56.0).to_radians(),
            aspect,
            time,
        })
    }
}
