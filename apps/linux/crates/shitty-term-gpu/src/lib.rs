//! The iced 0.14 wgpu terminal widget: cell geometry, theming, a CPU glyph
//! atlas, the terminal shader, the render program/pipeline, sixel texture
//! caching, and input translation onto the `shitty-vt` session.

pub mod atlas;
pub mod input;
pub mod metrics;
pub mod render;
pub mod shader;
pub mod sixel;
pub mod theme;

pub use atlas::{FontSystem, GlyphAtlas, GlyphEntry, GlyphKey, Raster};
pub use input::{InputState, handle_event, map_key, map_modifiers};
pub use metrics::{CellMetrics, cell_at, cell_rect, grid_size};
pub use render::{TerminalPipeline, TerminalPrimitive, TerminalProgram};
pub use shader::WGSL;
pub use sixel::SixelCache;
pub use theme::TerminalTheme;
