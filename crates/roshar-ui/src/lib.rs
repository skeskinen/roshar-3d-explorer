//! The explorer's interface and controls, shared by `roshar-window` and `roshar-view`.

pub mod areas;
pub mod destinations;
pub mod explorer;
pub mod flight;
pub mod geo;
pub mod gpu;
mod hearing;
pub mod hud;
pub mod input;
pub mod labels;
pub mod measure;
mod outlook;
pub mod painter;
pub mod places;
pub mod realm;
pub mod scene;
pub mod search;
pub mod text;
pub mod timeline;
mod walk;

pub use explorer::{Explorer, Phase, WeatherMode};
pub use gpu::HudRenderer;
pub use hearing::Volume;
pub use input::{Key, Step, parse_steps};
pub use realm::Realm;

/// The compiled pack, when it has been built. All tests share it: loading takes seconds.
#[cfg(test)]
fn built_world() -> Option<std::sync::Arc<roshar_pack::WorldPack>> {
    use std::sync::{Arc, OnceLock};
    static WORLD: OnceLock<Option<Arc<roshar_pack::WorldPack>>> = OnceLock::new();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../world/build/roshar.world"
    );
    WORLD
        .get_or_init(|| {
            let bytes = std::fs::read(path).ok()?;
            Some(Arc::new(roshar_pack::codec::decode_world(&bytes).unwrap()))
        })
        .clone()
}
