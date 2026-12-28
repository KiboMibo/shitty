//! CPU-side glyph atlas: font resolution (fontdb), shaping + rasterization
//! (swash) into R8 coverage bitmaps, and a shelf-packed atlas. GPU upload
//! lives in the render pipeline so these tests need no device.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use fontdb::{Family, Query, Stretch, Style, Weight};
use swash::scale::{Render, ScaleContext, Source, image::Content};
use swash::shape::ShapeContext;
use swash::{Charmap, FontRef};

/// One rasterized cluster: R8 coverage plus placement relative to the pen.
/// `bearing_x` is the offset from pen x to the left edge; `bearing_y` is
/// the height of the top edge above the baseline.
#[derive(Debug, Clone)]
pub struct Raster {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
    pub advance: f32,
}

pub struct FontSystem {
    pub db: fontdb::Database,
    pub chain: Vec<fontdb::ID>,
    pub symbols: Vec<(fontdb::ID, RangeInclusive<u32>)>,
    pub scaler: ScaleContext,
    shape: ShapeContext,
    families: Vec<String>,
    pub size_px: f32,
}

impl FontSystem {
    pub fn new(families: &[String], symbols: &[shitty_config::SymbolFont], size_px: f32) -> Self {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        Self::build(db, families, symbols, size_px)
    }

    fn build(
        db: fontdb::Database,
        families: &[String],
        symbols: &[shitty_config::SymbolFont],
        size_px: f32,
    ) -> Self {
        let mut chain = Vec::new();
        for name in families {
            let query = Query {
                families: &[Family::Name(name)],
                weight: Weight::NORMAL,
                stretch: Stretch::Normal,
                style: Style::Normal,
            };
            if let Some(id) = db.query(&query) {
                if !chain.contains(&id) {
                    chain.push(id);
                }
            }
        }
        // Fallback: the default monospace face.
        let mono = Query {
            families: &[Family::Monospace],
            weight: Weight::NORMAL,
            stretch: Stretch::Normal,
            style: Style::Normal,
        };
        if let Some(id) = db.query(&mono) {
            if !chain.contains(&id) {
                chain.push(id);
            }
        }

        let mut symbol_faces = Vec::new();
        for symbol in symbols {
            let query = Query {
                families: &[Family::Name(&symbol.font)],
                weight: Weight::NORMAL,
                stretch: Stretch::Normal,
                style: Style::Normal,
            };
            if let Some(id) = db.query(&query) {
                let range = match (symbol.first, symbol.last) {
                    (Some(first), Some(last)) => first..=last,
                    _ => 0xE000..=0xF8FF, // Private Use Area when unspecified
                };
                symbol_faces.push((id, range));
            }
        }

        FontSystem {
            db,
            chain,
            symbols: symbol_faces,
            scaler: ScaleContext::new(),
            shape: ShapeContext::new(),
            families: families.to_vec(),
            size_px,
        }
    }

    fn covers(&self, id: fontdb::ID, c: char) -> bool {
        self.db
            .with_face_data(id, |data, index| {
                FontRef::from_index(data, index as usize)
                    .map(|font| Charmap::from_font(&font).map(c) != 0)
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    /// Pick a face for a cluster: a symbol face whose range covers the first
    /// codepoint wins; otherwise the requested weight/style if it covers the
    /// cluster; otherwise the first chain face that covers it.
    pub fn face_for(&self, cluster: &str, bold: bool, italic: bool) -> Option<fontdb::ID> {
        let c = cluster.chars().next()?;
        let cp = u32::from(c);
        for (id, range) in &self.symbols {
            if range.contains(&cp) && self.covers(*id, c) {
                return Some(*id);
            }
        }
        if bold || italic {
            let families: Vec<Family<'_>> =
                self.families.iter().map(|f| Family::Name(f)).collect();
            let query = Query {
                families: &families,
                weight: if bold { Weight::BOLD } else { Weight::NORMAL },
                stretch: Stretch::Normal,
                style: if italic { Style::Italic } else { Style::Normal },
            };
            if let Some(id) = self.db.query(&query) {
                if self.covers(id, c) {
                    return Some(id);
                }
            }
        }
        self.chain.iter().copied().find(|id| self.covers(*id, c))
    }

    /// Shape and rasterize a cluster into one R8 coverage bitmap.
    pub fn rasterize(&mut self, cluster: &str, face: fontdb::ID, size_px: f32) -> Option<Raster> {
        let db = &self.db;
        let shape = &mut self.shape;
        let scaler = &mut self.scaler;
        db.with_face_data(face, |data, index| {
            let font = FontRef::from_index(data, index as usize)?;

            let mut shaper = shape.builder(font).size(size_px).build();
            shaper.add_str(cluster);
            let mut glyphs: Vec<(swash::GlyphId, f32, f32, f32)> = Vec::new();
            shaper.shape_with(|cluster| {
                for glyph in cluster.glyphs {
                    glyphs.push((glyph.id, glyph.x, glyph.y, glyph.advance));
                }
            });
            if glyphs.is_empty() {
                return None;
            }

            let render = Render::new(&[Source::Outline]);
            let mut scaler = scaler.builder(font).size(size_px).hint(true).build();
            // (pen_x, pen_y, image) in y-up font space, baseline at 0.
            let mut images: Vec<(f32, f32, swash::scale::image::Image)> = Vec::new();
            for (id, gx, gy, _advance) in &glyphs {
                if let Some(image) = render.render(&mut scaler, *id) {
                    if image.content == Content::Mask {
                        images.push((*gx, *gy, image));
                    }
                }
            }
            if images.is_empty() {
                return None;
            }

            let (mut x_min, mut x_max) = (i32::MAX, i32::MIN);
            let (mut y_min, mut y_max) = (i32::MAX, i32::MIN);
            for (gx, gy, image) in &images {
                let p = image.placement;
                let left = *gx as i32 + p.left;
                let top = p.top - *gy as i32;
                x_min = x_min.min(left);
                x_max = x_max.max(left + p.width as i32);
                y_max = y_max.max(top);
                y_min = y_min.min(top - p.height as i32);
            }
            let width = (x_max - x_min).max(0) as u32;
            let height = (y_max - y_min).max(0) as u32;
            if width == 0 || height == 0 {
                return None;
            }
            let mut pixels = vec![0u8; width as usize * height as usize];
            for (gx, gy, image) in &images {
                let p = image.placement;
                let ox = (*gx as i32 + p.left) - x_min;
                let oy = y_max - (p.top - *gy as i32);
                for row in 0..p.height {
                    for col in 0..p.width {
                        let dx = ox + col as i32;
                        let dy = oy + row as i32;
                        if dx >= 0 && dy >= 0 && (dx as u32) < width && (dy as u32) < height {
                            let src = (row * p.width + col) as usize;
                            let dst = (dy as u32 * width + dx as u32) as usize;
                            pixels[dst] = pixels[dst].max(image.data[src]);
                        }
                    }
                }
            }
            let advance = glyphs.iter().map(|g| g.3).sum();
            Some(Raster {
                pixels,
                width,
                height,
                bearing_x: x_min,
                bearing_y: y_max,
                advance,
            })
        })
        .flatten()
    }
}

/// Atlas key: cluster + face + size in tenths of a pixel (HiDPI via size).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    pub cluster: String,
    pub face: fontdb::ID,
    pub size_tenths: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlyphEntry {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub bearing_x: i32,
    pub bearing_y: i32,
}

#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    x: u32,
}

/// Shelf-packed R8 atlas. Grows by doubling its edge and repacking every
/// entry from a kept raster cache when full.
pub struct GlyphAtlas {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
    entries: HashMap<GlyphKey, GlyphEntry>,
    rasters: HashMap<GlyphKey, Raster>,
    shelves: Vec<Shelf>,
    dirty: bool,
}

impl GlyphAtlas {
    pub fn new() -> Self {
        GlyphAtlas {
            pixels: vec![0u8; 1024 * 1024],
            width: 1024,
            height: 1024,
            entries: HashMap::new(),
            rasters: HashMap::new(),
            shelves: Vec::new(),
            dirty: false,
        }
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn get_or_insert(&mut self, key: GlyphKey, raster: &Raster) -> GlyphEntry {
        if let Some(entry) = self.entries.get(&key) {
            return *entry;
        }
        let (x, y) = loop {
            if let Some(pos) = self.place(raster.width, raster.height) {
                break pos;
            }
            self.grow();
        };
        self.insert_at(key, raster, x, y)
    }

    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        for shelf in &mut self.shelves {
            if h <= shelf.height && shelf.x + w <= self.width {
                let (x, y) = (shelf.x, shelf.y);
                shelf.x += w;
                return Some((x, y));
            }
        }
        let y = self.shelves.last().map(|s| s.y + s.height).unwrap_or(0);
        if w > self.width || y + h > self.height {
            return None;
        }
        self.shelves.push(Shelf { y, height: h, x: w });
        Some((0, y))
    }

    fn insert_at(&mut self, key: GlyphKey, raster: &Raster, x: u32, y: u32) -> GlyphEntry {
        for row in 0..raster.height {
            for col in 0..raster.width {
                let src = (row * raster.width + col) as usize;
                let dst = ((y + row) * self.width + (x + col)) as usize;
                self.pixels[dst] = raster.pixels[src];
            }
        }
        let entry = GlyphEntry {
            x,
            y,
            w: raster.width,
            h: raster.height,
            bearing_x: raster.bearing_x,
            bearing_y: raster.bearing_y,
        };
        self.entries.insert(key.clone(), entry);
        self.rasters.insert(key, raster.clone());
        self.dirty = true;
        entry
    }

    fn grow(&mut self) {
        self.width *= 2;
        self.height *= 2;
        self.pixels = vec![0u8; self.width as usize * self.height as usize];
        self.shelves.clear();
        let saved: Vec<(GlyphKey, Raster)> = self.rasters.drain().collect();
        self.entries.clear();
        for (key, raster) in saved {
            let (x, y) = self
                .place(raster.width, raster.height)
                .expect("repack fits in the doubled atlas");
            self.insert_at(key, &raster, x, y);
        }
        self.dirty = true;
    }
}

impl Default for GlyphAtlas {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../ext/fonts/JetBrainsMonoNerdFont-Regular.ttf")
    }

    fn nerd_system() -> (FontSystem, fontdb::ID) {
        let mut db = fontdb::Database::new();
        db.load_font_file(fixture_path()).expect("font fixture");
        let id = db.faces().next().expect("one face").id;
        let family = db.face(id).unwrap().families[0].0.clone();
        let symbols = [shitty_config::SymbolFont {
            font: family.clone(),
            first: None,
            last: None,
        }];
        let system = FontSystem::build(db, &[family], &symbols, 16.0);
        (system, id)
    }

    #[test]
    fn rasterize_a_has_coverage_and_advance() {
        let (mut system, id) = nerd_system();
        let raster = system.rasterize("A", id, 16.0).expect("rasterized A");
        assert!(raster.width > 0 && raster.height > 0);
        assert!(raster.pixels.iter().any(|&p| p > 0), "no coverage");
        assert!(raster.advance > 0.0);
        assert_eq!(raster.pixels.len(), (raster.width * raster.height) as usize);
    }

    #[test]
    fn atlas_entries_do_not_overlap() {
        let (mut system, id) = nerd_system();
        let mut atlas = GlyphAtlas::new();
        let ra = system.rasterize("A", id, 16.0).unwrap();
        let rb = system.rasterize("B", id, 16.0).unwrap();
        let ea = atlas.get_or_insert(
            GlyphKey { cluster: "A".into(), face: id, size_tenths: 160 },
            &ra,
        );
        let eb = atlas.get_or_insert(
            GlyphKey { cluster: "B".into(), face: id, size_tenths: 160 },
            &rb,
        );
        let overlap_x = ea.x < eb.x + eb.w && eb.x < ea.x + ea.w;
        let overlap_y = ea.y < eb.y + eb.h && eb.y < ea.y + ea.h;
        assert!(!(overlap_x && overlap_y), "entries overlap: {ea:?} {eb:?}");
        assert!(atlas.take_dirty());
        assert!(!atlas.take_dirty());
    }

    #[test]
    fn pua_symbol_override_picks_nerd_face() {
        let (system, id) = nerd_system();
        // U+E0A0 is in the default PUA symbol range and covered by the nerd face.
        let face = system.face_for("\u{E0A0}", false, false).expect("a face");
        assert_eq!(face, id);
    }

    #[test]
    fn atlas_grows_and_repacks() {
        let mut atlas = GlyphAtlas::new();
        // A raster taller than the atlas forces a grow on insert.
        let big = Raster {
            pixels: vec![1u8; 2000 * 8],
            width: 2000,
            height: 8,
            bearing_x: 0,
            bearing_y: 8,
            advance: 8.0,
        };
        let key = GlyphKey { cluster: "x".into(), face: fontdb::ID::default(), size_tenths: 160 };
        let entry = atlas.get_or_insert(key, &big);
        assert!(atlas.size().0 >= 2000);
        assert_eq!(entry.w, 2000);
        assert!(atlas.pixels().iter().any(|&p| p == 1));
    }
}
