//! cosmic-text 0.19 selects a face and shapes wght only. Keep its fallback, word and
//! BiDi decisions, then shape each affected run at its full design location. Doing this
//! before layout accounts for GSUB, GPOS, variable metrics, caret positions and wrapping.

mod axes;
mod buffer;
pub use axes::{FontAxes, variation_key};
pub use buffer::ShapedText;

use cosmic_text::harfrust::{
    Direction, Feature, ShapePlan, ShapePlanKey, ShaperData, ShaperInstance, UnicodeBuffer,
    Variation,
};
use cosmic_text::skrifa::{FontRef, MetadataProvider, Tag, instance::Size};
use cosmic_text::{BufferLine, FontSystem, ShapeBuffer, ShapeGlyph, ShapeLine, fontdb};
use nativeview_abi::{NvFontSetting, NvTextParagraphView};
use nativeview_layout::{paragraph_run_variations, paragraph_runs};
use nativeview_store::lru::{FastBuildHasher, IdentityU64BuildHasher, SlabLru};

/// Maximum distinct design locations retained per face by each shaping and paint cache.
pub const MAX_VARIANTS_PER_FACE: usize = 16;

struct Instance {
    location: ShaperInstance,
    scale: f32,
    ascent: f32,
    descent: f32,
}

struct Shaper {
    data: ShaperData,
    instances: SlabLru<u64, Instance, IdentityU64BuildHasher>,
    plans: Vec<ShapePlan>,
}

struct Face {
    axes: FontAxes,
    index: u32,
    shaper: Option<Box<Shaper>>,
}

/// Bound both faces and distinct sizes per face. A static face stores only a negative
/// lookup. Variable data borrows the same fontdb mapping as cosmic-text.
pub(crate) struct Variations {
    faces: SlabLru<fontdb::ID, Face, FastBuildHasher>,
    layout: ShapeBuffer,
    buffer: UnicodeBuffer,
    features: Vec<Feature>,
    glyphs: Vec<ShapeGlyph>,
}

impl Default for Variations {
    fn default() -> Self {
        Self {
            faces: SlabLru::bounded_with_hasher(32, FastBuildHasher),
            layout: ShapeBuffer::default(),
            buffer: UnicodeBuffer::new(),
            features: Vec::new(),
            glyphs: Vec::new(),
        }
    }
}

impl Variations {
    fn face(&mut self, fs: &FontSystem, id: fontdb::ID) -> Option<&mut Face> {
        if !self.faces.contains_key(&id) {
            let face = fs.db().with_face_data(id, |bytes, index| {
                let font = FontRef::from_index(bytes, index).ok()?;
                Some(Face {
                    axes: FontAxes::read(&font),
                    index,
                    shaper: None,
                })
            })??;
            self.faces.insert(id, face, 0);
        }
        self.faces.get_mut(&id)
    }

    pub(crate) fn axes(&mut self, fs: &FontSystem, id: fontdb::ID) -> Option<FontAxes> {
        self.face(fs, id).map(|f| f.axes)
    }

    fn apply(
        &mut self,
        fs: &mut FontSystem,
        line: &mut ShapeLine,
        input: &BufferLine,
        size: f32,
        view: Option<&NvTextParagraphView>,
        tab_width: u16,
    ) {
        let mut x = 0.0;
        for span in &mut line.spans {
            for word in &mut span.words {
                let mut i = 0;
                while let Some(first) = word.glyphs.get(i) {
                    let end = i + word.glyphs[i..]
                        .iter()
                        .take_while(|g| {
                            g.font_id == first.font_id
                                && g.font_weight == first.font_weight
                                && g.metadata == first.metadata
                        })
                        .count();
                    let settings = view
                        .and_then(|v| {
                            paragraph_runs(v)
                                .get(first.metadata)
                                .map(|r| paragraph_run_variations(v, r))
                        })
                        .unwrap_or_default();
                    let fs_px = first.metrics_opt.map_or(size, |m| m.font_size);
                    let run = &word.glyphs[i..end];
                    let Some(axes) = self
                        .axes(fs, first.font_id)
                        .filter(|axes| axes.needs_shaping(settings))
                    else {
                        x += run.iter().map(|g| g.x_advance).sum::<f32>();
                        i = end;
                        continue;
                    };
                    let start_byte = run.iter().map(|g| g.start).min().unwrap_or_default();
                    let end_byte = run.iter().map(|g| g.end).max().unwrap_or_default();
                    let run_spec = Run {
                        first,
                        input,
                        start: start_byte,
                        end: end_byte,
                        rtl: span.level.is_rtl(),
                        paragraph_rtl: line.rtl,
                        axes,
                        size: fs_px,
                        settings,
                    };
                    self.glyphs.clear();
                    self.reshape(fs, run_spec);
                    if self.glyphs.is_empty() {
                        x += run.iter().map(|g| g.x_advance).sum::<f32>();
                        i = end;
                        continue;
                    }
                    for glyph in &mut self.glyphs {
                        if input.text().get(glyph.start..glyph.end) == Some("\t") {
                            let step = f32::from(tab_width) * glyph.x_advance;
                            if step > 0.0 {
                                glyph.x_advance = ((x / step).floor() + 1.0) * step - x;
                            }
                        }
                        x += glyph.x_advance;
                    }
                    let n = self.glyphs.len();
                    word.glyphs.splice(i..end, self.glyphs.drain(..));
                    i += n;
                }
            }
        }
    }

    fn reshape(&mut self, fs: &mut FontSystem, run: Run<'_>) -> Option<()> {
        let first = run.first;
        let text = run.input.text().get(run.start..run.end)?;
        let face = self.faces.get_mut(&first.font_id)?;
        let font = fs.get_font(first.font_id, first.font_weight)?;
        let font_ref = FontRef::from_index(font.data(), face.index).ok()?;
        let shaper = face.shaper.get_or_insert_with(|| {
            Box::new(Shaper {
                data: ShaperData::new(&font_ref),
                instances: SlabLru::bounded_with_hasher(MAX_VARIANTS_PER_FACE, IdentityU64BuildHasher),
                plans: Vec::new(),
            })
        });
        let coords = run
            .axes
            .resolve(run.size, first.font_weight.0, run.settings);
        let key = variation_key(coords.clone())?;
        if !shaper.instances.contains_key(&key) {
            let location = ShaperInstance::from_variations(
                &font_ref,
                coords.map(|s| Variation {
                    tag: Tag::from_be_bytes(s.tag.to_be_bytes()),
                    value: s.value,
                }),
            );
            let metrics = font_ref.metrics(Size::unscaled(), location.coords());
            let scale = f32::from(metrics.units_per_em);
            if scale == 0.0 {
                return None;
            }
            shaper.instances.insert(
                key,
                Instance {
                    location,
                    scale,
                    ascent: metrics.ascent / scale,
                    descent: -metrics.descent / scale,
                },
                0,
            );
        }
        let instance = shaper.instances.get(&key)?;
        let font = shaper
            .data
            .shaper(&font_ref)
            .instance(Some(&instance.location))
            .build();
        let mut buffer = std::mem::take(&mut self.buffer);
        buffer.set_direction(if run.rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buffer.push_str(if text == "\t" { " " } else { text });
        buffer.guess_segment_properties();
        let attrs = run.input.attrs_list().get_span(run.start);
        self.features.clear();
        self.features
            .extend(attrs.font_features.features.iter().map(|feature| {
                Feature::new(
                    Tag::new(feature.tag.as_bytes()),
                    feature.value,
                    0..usize::MAX,
                )
            }));
        let language = buffer.language();
        let script = Some(buffer.script());
        let plan_key = ShapePlanKey::new(script, buffer.direction())
            .features(&self.features)
            .instance(Some(&instance.location))
            .language(language.as_ref());
        // Whitespace, punctuation and letters alternate scripts even in simple Latin text.
        // Match cosmic-text's six-plan window so these transitions reuse the compiled plan.
        let plan = if let Some(plan) = shaper.plans.iter().find(|p| plan_key.matches(p)) {
            plan
        } else {
            if shaper.plans.len() == 6 {
                shaper.plans.remove(0);
            }
            shaper.plans.push(ShapePlan::new(
                &font, buffer.direction(), script, language.as_ref(), &self.features,
            ));
            shaper.plans.last()?
        };
        let result = font.shape_with_plan(plan, buffer, &self.features);
        let infos = result.glyph_infos();
        let mut boundary = run.end;
        // Walk from logical end to start, assigning every glyph in a cluster the same range.
        let mut previous = run.end;
        for i in 0..infos.len() {
            let idx = if run.rtl { i } else { infos.len() - 1 - i };
            let info = &infos[idx];
            let pos = &result.glyph_positions()[idx];
            let start = run.start + info.cluster as usize;
            if start != previous {
                boundary = previous;
                previous = start;
            }
            self.glyphs.push(ShapeGlyph {
                start,
                end: boundary,
                glyph_id: info.glyph_id as u16,
                x_advance: pos.x_advance as f32 / instance.scale
                    + attrs.letter_spacing_opt.map_or(0.0, |s| s.0),
                y_advance: pos.y_advance as f32 / instance.scale,
                x_offset: pos.x_offset as f32 / instance.scale,
                y_offset: pos.y_offset as f32 / instance.scale,
                ascent: instance.ascent,
                descent: instance.descent,
                ..first.clone()
            });
        }
        if run.rtl == run.paragraph_rtl {
            self.glyphs.reverse();
        }
        self.buffer = result.clear();
        Some(())
    }
}

struct Run<'a> {
    first: &'a ShapeGlyph,
    input: &'a BufferLine,
    start: usize,
    end: usize,
    rtl: bool,
    paragraph_rtl: bool,
    axes: FontAxes,
    size: f32,
    settings: &'a [NvFontSetting],
}
