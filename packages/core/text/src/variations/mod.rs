//! cosmic-text 0.19 selects a face and shapes wght only. Keep its fallback, word and
//! BiDi decisions, then shape each affected run at its full design location. Doing this
//! before layout accounts for GSUB, GPOS, variable metrics, caret positions and wrapping.

mod axes;
mod buffer;
mod marks;
pub use axes::{FontAxes, variation_key};
pub use buffer::ShapedText;

use cosmic_text::harfrust::{
    Direction, Feature, ShapePlan, ShapePlanKey, ShaperData, ShaperInstance, UnicodeBuffer,
    Variation,
};
use cosmic_text::skrifa::{FontRef, MetadataProvider, Tag, instance::Size};
use cosmic_text::{
    BufferLine, CacheKeyFlags, FontSystem, ShapeBuffer, ShapeGlyph, ShapeLine, ShapeWord, Shaping,
    Style, fontdb,
};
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
    epoch: u64,
    faces: SlabLru<fontdb::ID, Face, FastBuildHasher>,
    layout: ShapeBuffer,
    buffer: UnicodeBuffer,
    features: Vec<Feature>,
    glyphs: Vec<ShapeGlyph>,
}

impl Default for Variations {
    fn default() -> Self {
        Self {
            epoch: 0,
            faces: SlabLru::bounded_with_hasher(32, FastBuildHasher),
            layout: ShapeBuffer::default(),
            buffer: UnicodeBuffer::new(),
            features: Vec::new(),
            glyphs: Vec::new(),
        }
    }
}

impl Variations {
    pub(crate) fn ensure_epoch(&mut self, epoch: u64) {
        if self.epoch != epoch {
            *self = Self {
                epoch,
                ..Self::default()
            };
        }
    }

    fn face(&mut self, fs: &FontSystem, id: fontdb::ID) -> Option<&mut Face> {
        if !self.faces.contains_key(&id) {
            let face = Face {
                axes: FontAxes::read(fs.db(), id)?,
                index: fs.db().face(id)?.index,
                shaper: None,
            };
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
        let settings_for = |idx| {
            view.and_then(|v| {
                paragraph_runs(v)
                    .get(idx)
                    .map(|r| paragraph_run_variations(v, r))
            })
            .unwrap_or_default()
        };
        let mut x = 0.0;
        let has_tabs = input.text().as_bytes().contains(&b'\t');
        let is_tab =
            |g: &ShapeGlyph| has_tabs && input.text().as_bytes().get(g.start) == Some(&b'\t');
        for span in &mut line.spans {
            for word in &mut span.words {
                let mut i = 0;
                while let Some(first) = word.glyphs.get(i) {
                    let settings = settings_for(first.metadata);
                    let axes = self.axes(fs, first.font_id).unwrap_or_default();
                    let mut end = i + 1;
                    let tab = is_tab(first);
                    if tab {
                        // A tab and its combining marks share a byte range. Consume
                        // the whole cluster before reshaping that range once.
                        end += word.glyphs[end..]
                            .iter()
                            .take_while(|g| g.start == first.start)
                            .count();
                    }
                    self.glyphs.clear();
                    if axes.needs_shaping(settings) && (!tab || first.end > first.start + 1) {
                        let px = first.metrics_opt.map_or(size, |m| m.font_size);
                        let key = variation_key(axes.resolve(px, first.font_weight.0, settings));
                        let mut range = first.start..first.end;
                        let attrs = input.attrs_list().get_span(first.start);
                        // Preserve kerning and joining through paint-only boundaries. After
                        // fallback the next glyph in visual order may skip a logical cluster.
                        for g in &word.glyphs[end..] {
                            if tab
                                || is_tab(g)
                                || g.font_id != first.font_id
                                || g.font_weight != first.font_weight
                                || g.metrics_opt.map_or(size, |m| m.font_size) != px
                                || (g.metadata != first.metadata
                                    && variation_key(axes.resolve(
                                        px,
                                        g.font_weight.0,
                                        settings_for(g.metadata),
                                    )) != key)
                                || input.attrs_list().get_span(g.start).font_features
                                    != attrs.font_features
                                || g.start > range.end
                                || g.end < range.start
                            {
                                break;
                            }
                            range.start = range.start.min(g.start);
                            range.end = range.end.max(g.end);
                            end += 1;
                        }
                        self.reshape(
                            fs,
                            Run {
                                first,
                                input,
                                start: range.start,
                                end: range.end,
                                rtl: span.level.is_rtl(),
                                paragraph_rtl: line.rtl,
                                axes,
                                size: px,
                                settings,
                            },
                        );
                    } else if !tab {
                        // A static face needs no per-glyph location lookup.
                        end += word.glyphs[end..]
                            .iter()
                            .take_while(|g| {
                                !is_tab(g)
                                    && g.font_id == first.font_id
                                    && g.metadata == first.metadata
                            })
                            .count();
                    }
                    if self.glyphs.is_empty() {
                        i = end;
                    } else {
                        let n = self.glyphs.len();
                        word.glyphs.splice(i..end, self.glyphs.drain(..));
                        i += n;
                    }
                }
                // A word can contain several tabs. Position each cluster once
                // before snapping it to the pen left by the preceding clusters.
                for cluster in word.glyphs.chunk_by_mut(|a, b| a.start == b.start) {
                    marks::position(
                        fs,
                        input.attrs_list(),
                        cluster,
                        span.level.is_rtl(),
                        line.rtl,
                    );
                    if !has_tabs {
                        continue;
                    }
                    if is_tab(&cluster[0]) {
                        // A run opposite the paragraph pen is stored backwards.
                        let base = if span.level.is_rtl() == line.rtl {
                            0
                        } else {
                            cluster.len() - 1
                        };
                        let tab = &cluster[base];
                        let px = tab.metrics_opt.map_or(size, |m| m.font_size);
                        let space = self.tab_space(
                            fs,
                            input,
                            tab,
                            span.level,
                            px,
                            settings_for(tab.metadata),
                        );
                        let advance = if px > 0.0 {
                            tab_advance(x, space * px, tab_width) / px
                        } else {
                            0.0
                        };
                        marks::set_advance(cluster, base, line.rtl, advance);
                    }
                    for glyph in cluster {
                        x += glyph.width(size);
                    }
                }
            }
        }
    }

    // cosmic-text pre-snaps a bare tab and can substitute a fallback face
    // for the entire cluster when a follower is missing. Shape just the tab
    // in the original style to recover its unsnapped space advance.
    fn tab_space(
        &mut self,
        fs: &mut FontSystem,
        input: &BufferLine,
        tab: &ShapeGlyph,
        level: unicode_bidi::Level,
        size: f32,
        settings: &[NvFontSetting],
    ) -> f32 {
        let start = tab.start;
        let mut word = ShapeWord {
            blank: true,
            glyphs: std::mem::take(&mut self.glyphs),
        };
        word.build(
            fs,
            input.text(),
            input.attrs_list(),
            start..start + 1,
            level,
            true,
            Shaping::Advanced,
        );
        self.glyphs = word.glyphs;
        let Some(space) = self.glyphs.pop() else {
            return 0.0;
        };
        let axes = self.axes(fs, space.font_id).unwrap_or_default();
        if axes.needs_shaping(settings) {
            self.glyphs.clear();
            self.reshape(
                fs,
                Run {
                    first: &space,
                    input,
                    start,
                    end: start + 1,
                    rtl: level.is_rtl(),
                    paragraph_rtl: level.is_rtl(),
                    axes,
                    size,
                    settings,
                },
            );
            if let Some(shaped) = self.glyphs.first() {
                return shaped.x_advance;
            }
        }
        space.x_advance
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
                instances: SlabLru::bounded_with_hasher(
                    MAX_VARIANTS_PER_FACE,
                    IdentityU64BuildHasher,
                ),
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
        if let Some(marks) = text.strip_prefix('\t') {
            // Each push_str starts its byte offsets at zero. Keep the followers'
            // source offsets when substituting a space for the leading tab.
            buffer.add(' ', 0);
            for (offset, ch) in marks.char_indices() {
                buffer.add(ch, (offset + 1) as u32);
            }
        } else {
            buffer.push_str(text);
        }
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
                &font,
                buffer.direction(),
                script,
                language.as_ref(),
                &self.features,
            ));
            shaper.plans.last()?
        };
        let result = font.shape_with_plan(plan, buffer, &self.features);
        let infos = result.glyph_infos();
        let upright = fs.db().face(first.font_id)?.style == Style::Normal;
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
            let attrs = run.input.attrs_list().get_span(start);
            let mut cache_key_flags = attrs.cache_key_flags;
            if upright && attrs.style != Style::Normal {
                cache_key_flags |= CacheKeyFlags::FAKE_ITALIC;
            }
            self.glyphs.push(ShapeGlyph {
                metadata: attrs.metadata,
                color_opt: attrs.color_opt,
                metrics_opt: attrs.metrics_opt.map(Into::into),
                cache_key_flags,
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

/// Leave at least half a space to the next stop. The remainder also
/// handles a pen rounded just short of an exact multiple of the step.
fn tab_advance(x: f32, space: f32, columns: u16) -> f32 {
    let step = space * f32::from(columns);
    if step <= 0.0 || !step.is_finite() {
        return 0.0;
    }
    let gap = step - x.rem_euclid(step);
    if gap < space * 0.5 { gap + step } else { gap }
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

#[cfg(test)]
mod tests;
