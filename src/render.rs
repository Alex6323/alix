use serde::{Deserialize, Serialize};

use crate::{card::Card, inline::DisplayProjector};

// Struct variants (not newtype) because serde's internal tagging can't tag
// newtype variants; wire shape is `{"kind": ..., "text": ...}` (docs/API.md).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum ContentUnit {
    Sentence {
        text: String,
        runs: Vec<crate::inline::InlineRun>,
    },
    Code {
        lines: Vec<String>,
    },
    /// A frozen mermaid fence, rendered: occupies the fence's own slot in
    /// the stream. `src` is an absolute file path in the library projection;
    /// the HTTP layer rewrites it to a `/img/<key>` URL. `width`/`height`
    /// are LOGICAL pixels (the raster is 2x); `alt` carries the fence
    /// source, the accessible representation while nothing is masked.
    Diagram {
        src: String,
        width: u32,
        height: u32,
        alt: String,
        /// Overlay regions in RASTER pixel space (the PNG's own pixels, the
        /// space `naturalWidth` placement uses); absent on an unmasked
        /// diagram, so the committed 6a wire shape stands.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        regions: Vec<crate::review::RegionView>,
        /// The post-answer accessible text: asked labels revealed, sibling
        /// and cover labels still masked. Absent when nothing is masked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revealed_alt: Option<String>,
    },
    Checklist {
        items: Vec<ChecklistItem>,
    },
    /// A bare pipe table (one no mapping claimed), aligned per the GFM
    /// delimiter-row colons. Rows are padded or truncated to the header
    /// width for display; only the mapped-card table enforces widths.
    Table {
        aligns: Vec<CellAlign>,
        header: Vec<Vec<crate::inline::InlineRun>>,
        rows: Vec<Vec<Vec<crate::inline::InlineRun>>>,
    },
    /// A bare blockquote run: quoted content, never a note. It carries its own
    /// units so a quotation can hold prose, code, or a list, and it is one
    /// block rather than a sequence of gradeable lines.
    Quote {
        units: Vec<ContentUnit>,
    },
}

/// One step of an answer as a client walks it: a line the learner must
/// produce, or a block that reveals whole and is never typed, a quotation run
/// or a table. A block step carries its own units so a client never parses
/// quote or pipe syntax, and spans are half-open into the DISPLAYED back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AnswerStep {
    Line {
        back_from: usize,
        back_to: usize,
    },
    Quote {
        back_from: usize,
        back_to: usize,
        units: Vec<ContentUnit>,
    },
    /// A pipe table: one block, revealed whole and never typed, carrying the
    /// aligned table as its single unit.
    Table {
        back_from: usize,
        back_to: usize,
        units: Vec<ContentUnit>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CellAlign {
    None,
    Left,
    Center,
    Right,
}

fn cell_align(delimiter_cell: &str) -> CellAlign {
    let left = delimiter_cell.starts_with(':');
    let right = delimiter_cell.ends_with(':');
    match (left, right) {
        (true, true) => CellAlign::Center,
        (true, false) => CellAlign::Left,
        (false, true) => CellAlign::Right,
        (false, false) => CellAlign::None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChecklistItem {
    pub checked: bool,
    pub text: String,
    pub runs: Vec<crate::inline::InlineRun>,
}

pub fn checklist_items(lines: &[&str]) -> Option<Vec<ChecklistItem>> {
    let mut projector = DisplayProjector::default();
    checklist_items_with(lines, &mut projector)
}

fn checklist_items_with(
    lines: &[&str],
    projector: &mut DisplayProjector,
) -> Option<Vec<ChecklistItem>> {
    let mut items = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let (checked, raw) = crate::parser::checklist::parse_line(line)?;
        let raw = raw.trim();
        items.push(ChecklistItem {
            checked,
            text: crate::inline::strip_inline(raw),
            runs: projector.project(raw),
        });
    }
    (!items.is_empty()).then_some(items)
}

pub fn note_views(card: &Card) -> Vec<crate::review::NoteView> {
    let mut projector = DisplayProjector::default();
    note_views_with(card, &mut projector)
}

pub(crate) fn note_views_with(
    card: &Card,
    projector: &mut DisplayProjector,
) -> Vec<crate::review::NoteView> {
    card.notes
        .iter()
        .map(|note| crate::review::NoteView {
            badge: note.badge,
            units: text_units_with(
                &note.body,
                projector,
                true,
                &mut plain_fences(&card.resolved_diagrams),
            ),
        })
        .collect()
}

pub(crate) fn hint_units_with(
    card: &Card,
    projector: &mut DisplayProjector,
) -> Vec<Vec<ContentUnit>> {
    card.hints
        .iter()
        .map(|hint| {
            text_units_with(
                hint,
                projector,
                true,
                &mut plain_fences(&card.resolved_diagrams),
            )
        })
        .collect()
}

pub(crate) fn answer_units_with(
    lines: &[String],
    projector: &mut DisplayProjector,
    diagrams: &[crate::card::ResolvedDiagram],
) -> Vec<ContentUnit> {
    text_units_with(
        &lines.join("\n"),
        projector,
        false,
        &mut plain_fences(diagrams),
    )
}

/// What a closed fence becomes: its info string and interior lines in, one
/// unit out.
type FenceResolver<'a> = dyn FnMut(&str, Vec<String>, &mut DisplayProjector) -> ContentUnit + 'a;

fn plain_fences(
    diagrams: &[crate::card::ResolvedDiagram],
) -> impl FnMut(&str, Vec<String>, &mut DisplayProjector) -> ContentUnit + '_ {
    move |info, lines, projector| fence_unit(info, lines, diagrams, projector)
}

/// The fence's own slot gets the rendered diagram when (and only when) a
/// resolved stamp fingerprints to the fence's interior; everything else
/// stays a Code unit, so an unfrozen or stale fence falls back to source
/// in place, never somewhere else.
fn fence_unit(
    info: &str,
    lines: Vec<String>,
    diagrams: &[crate::card::ResolvedDiagram],
    projector: &mut DisplayProjector,
) -> ContentUnit {
    if info.eq_ignore_ascii_case("math") && lines.iter().any(|line| !line.trim().is_empty()) {
        let source = lines.join("\n");
        return ContentUnit::Sentence {
            runs: projector.project_display_math(&source),
            text: source,
        };
    }
    if info.eq_ignore_ascii_case("mermaid") && !lines.is_empty() {
        let source = lines.join("\n");
        let print = crate::diagram::fingerprint(&source);
        if let Some(resolved) = diagrams.iter().find(|d| d.fingerprint == print) {
            return ContentUnit::Diagram {
                src: resolved.png.display().to_string(),
                width: resolved.geometry.logical_width,
                height: resolved.geometry.logical_height,
                alt: source,
                regions: Vec::new(),
                revealed_alt: None,
            };
        }
    }
    ContentUnit::Code { lines }
}

/// One flag per answer line: true when the line belongs to a block that
/// reveals whole and is never graded, a quotation or a table. Built from the
/// units, so nothing decides twice what one block is. A cloze card's back
/// lines are its hidden spans, so a span that IS `>` is exact text the
/// learner must reproduce, never authored quotation syntax.
pub(crate) fn card_block_flags(
    card: &crate::card::Card,
    space: crate::card::AnswerSpace,
) -> Vec<bool> {
    let lines = card.answer_lines(space);
    let mut flags = vec![false; lines.len()];
    if card.is_blank_card() {
        return flags;
    }
    let mut projector = DisplayProjector::default();
    for spanned in text_units_spanned(
        &lines.join("\n"),
        &mut projector,
        false,
        &mut plain_fences(&card.resolved_diagrams),
    ) {
        if matches!(
            spanned.unit,
            ContentUnit::Quote { .. } | ContentUnit::Table { .. }
        ) {
            for flag in flags.iter_mut().take(spanned.to).skip(spanned.from) {
                *flag = true;
            }
        }
    }
    flags
}

/// The answer lines a check may grade: the learner's own claims, with
/// supporting blocks dropped.
pub(crate) fn gradeable_answer_lines(
    card: &crate::card::Card,
    space: crate::card::AnswerSpace,
) -> Vec<String> {
    let blocked = card_block_flags(card, space);
    card.answer_lines(space)
        .iter()
        .zip(&blocked)
        .filter(|(_, in_block)| !**in_block)
        .map(|(line, _)| line.clone())
        .collect()
}

/// The answer as a learner READS it: every line kept, a quotation's marker
/// dropped. For a surface that shows the whole answer as one string rather
/// than grading its parts, where dropping a block would show a truncated
/// answer.
pub(crate) fn readable_answer_lines(
    card: &crate::card::Card,
    space: crate::card::AnswerSpace,
) -> Vec<String> {
    let blocked = card_block_flags(card, space);
    card.answer_lines(space)
        .iter()
        .zip(&blocked)
        .map(|(line, in_block)| {
            if *in_block {
                quote_body(line).unwrap_or(line).to_string()
            } else {
                line.clone()
            }
        })
        .collect()
}

/// The steps a client walks a card's answer in, over the lines it is SHOWN.
/// The units decide the grouping, so the displayed stream, the reveal count,
/// and the typed target can never disagree about what is one block.
pub(crate) fn card_answer_steps(
    card: &crate::card::Card,
    projector: &mut DisplayProjector,
    space: crate::card::AnswerSpace,
) -> Vec<AnswerStep> {
    let lines = card.answer_lines(space);
    let line = |index: usize| AnswerStep::Line {
        back_from: index,
        back_to: index + 1,
    };
    if card.is_blank_card() {
        return (0..lines.len()).map(line).collect();
    }
    let spanned = text_units_spanned(
        &lines.join("\n"),
        projector,
        false,
        &mut plain_fences(&card.resolved_diagrams),
    );
    let mut blocks = spanned.into_iter().filter_map(|spanned| {
        let (back_from, back_to) = (spanned.from, spanned.to);
        match spanned.unit {
            ContentUnit::Quote { units } => Some(AnswerStep::Quote {
                back_from,
                back_to,
                units,
            }),
            unit @ ContentUnit::Table { .. } => Some(AnswerStep::Table {
                back_from,
                back_to,
                units: vec![unit],
            }),
            _ => None,
        }
    });
    let mut next_block = blocks.next();
    let mut steps = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        match block_span(next_block.as_ref()) {
            Some((from, to)) if from == index => {
                steps.extend(next_block.take());
                next_block = blocks.next();
                index = to;
            }
            _ => {
                steps.push(line(index));
                index += 1;
            }
        }
    }
    steps
}

fn block_span(step: Option<&AnswerStep>) -> Option<(usize, usize)> {
    match step? {
        AnswerStep::Quote {
            back_from, back_to, ..
        }
        | AnswerStep::Table {
            back_from, back_to, ..
        } => Some((*back_from, *back_to)),
        AnswerStep::Line { .. } => None,
    }
}

/// A quote line's body. Only a bare `>` reaches an answer: a badge opens a
/// note, which the parser routes away from content.
pub(crate) fn quote_body(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// A unit with the half-open range of input lines it was built from.
/// Spans are recorded only so [`card_answer_steps`] can group an answer the
/// same way the units render it; they are never serialized.
struct SpannedUnit {
    unit: ContentUnit,
    from: usize,
    to: usize,
}

fn text_units_with(
    text: &str,
    projector: &mut DisplayProjector,
    split_prose_sentences: bool,
    fences: &mut FenceResolver<'_>,
) -> Vec<ContentUnit> {
    text_units_spanned(text, projector, split_prose_sentences, fences)
        .into_iter()
        .map(|spanned| spanned.unit)
        .collect()
}

/// Parse a tutor reply with the same prose and structural-block grammar used
/// by authored card content. Tutor replies have no frozen diagram assets, so
/// every non-math fence remains source code.
pub fn tutor_answer_units(text: &str) -> Vec<ContentUnit> {
    let mut projector = DisplayProjector::default();
    text_units_with(text, &mut projector, true, &mut plain_fences(&[]))
}

/// Exam text (a question, a rubric point, feedback) in the tutor's grammar,
/// but a prose run stays one unit: a question reads as one paragraph.
pub fn exam_text_units(text: &str) -> Vec<ContentUnit> {
    let mut projector = DisplayProjector::default();
    text_units_with(text, &mut projector, false, &mut plain_fences(&[]))
}

/// With `split_prose_sentences` set, one prose run can yield several units,
/// and they share that run's span; the answer path, the only caller that
/// reads spans, passes false.
fn text_units_spanned(
    text: &str,
    projector: &mut DisplayProjector,
    split_prose_sentences: bool,
    fences: &mut FenceResolver<'_>,
) -> Vec<SpannedUnit> {
    let mut units: Vec<ContentUnit> = Vec::new();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut code_fence: Option<(char, usize, String)> = None;
    let mut code: Vec<String> = Vec::new();
    let mut code_from = 0;
    let mut math_block: Option<Vec<String>> = None;
    let mut math_from = 0;
    let mut prose = String::new();
    let mut prose_from = 0;
    let mut checklist = Vec::new();
    let mut checklist_from = 0;

    let lines: Vec<&str> = text.lines().collect();
    let mut index = 0;
    while index < lines.len() {
        let logical = lines[index];
        let start = index;
        index += 1;
        // Whichever block opened first owns the other's marker until it
        // closes, which is the parser's own precedence: a `$$` inside a fence
        // is code, and a fence marker inside a `$$` block is math source.
        if let Some((marker, run)) = fence_marker(logical)
            && (code_fence.is_some() || math_block.is_none())
        {
            match &code_fence {
                Some((open_marker, open_run, info))
                    if crate::parser::closes_fence(
                        logical.trim_start(),
                        *open_marker,
                        *open_run,
                    ) =>
                {
                    // An empty fence keeps its unit slot: clients consume one
                    // fence-shaped unit per closed raw fence.
                    let block = std::mem::take(&mut code);
                    units.push(fences(info, block, projector));
                    spans.push((code_from, index));
                    code_fence = None;
                }
                None => {
                    flush_checklist(
                        &mut checklist,
                        &mut units,
                        &mut spans,
                        checklist_from,
                        start,
                    );
                    flush_prose(
                        &mut prose,
                        &mut units,
                        &mut spans,
                        prose_from,
                        start,
                        projector,
                        split_prose_sentences,
                    );
                    let info = fence_info(logical, marker);
                    code_fence = Some((marker, run, info.to_string()));
                    code_from = start;
                    code.clear();
                }
                Some(_) => {
                    code.push(logical.to_string());
                }
            }
            continue;
        }
        if code_fence.is_some() {
            code.push(logical.to_string());
            continue;
        }
        if let Some(body) = math_block.as_mut() {
            if logical.trim() == "$$" {
                let source = std::mem::take(body).join("\n");
                math_block = None;
                if !source.trim().is_empty() {
                    units.push(ContentUnit::Sentence {
                        runs: projector.project_display_math(&source),
                        text: source,
                    });
                    spans.push((math_from, index));
                }
            } else {
                body.push(logical.to_string());
            }
            continue;
        }
        if logical.trim() == "$$" {
            flush_checklist(
                &mut checklist,
                &mut units,
                &mut spans,
                checklist_from,
                start,
            );
            flush_prose(
                &mut prose,
                &mut units,
                &mut spans,
                prose_from,
                start,
                projector,
                split_prose_sentences,
            );
            math_block = Some(Vec::new());
            math_from = start;
            continue;
        }
        if logical.starts_with('|')
            && lines
                .get(index)
                .is_some_and(|next| crate::parser::is_delimiter_row(next))
            && let Some(header) = crate::parser::split_cells(logical)
            && let Some(delimiter) = crate::parser::split_cells(lines[index])
            && delimiter.len() == header.len()
        {
            flush_checklist(
                &mut checklist,
                &mut units,
                &mut spans,
                checklist_from,
                start,
            );
            flush_prose(
                &mut prose,
                &mut units,
                &mut spans,
                prose_from,
                start,
                projector,
                split_prose_sentences,
            );
            let aligns = delimiter.iter().map(|cell| cell_align(cell)).collect();
            index += 1;
            let mut rows = Vec::new();
            while let Some(cells) = lines
                .get(index)
                .filter(|line| line.starts_with('|'))
                .and_then(|line| crate::parser::split_cells(line))
            {
                let mut cells = cells;
                cells.resize(header.len(), String::new());
                rows.push(
                    cells
                        .iter()
                        .map(|cell| projector.project(cell))
                        .collect::<Vec<_>>(),
                );
                index += 1;
            }
            units.push(ContentUnit::Table {
                aligns,
                header: header.iter().map(|cell| projector.project(cell)).collect(),
                rows,
            });
            spans.push((start, index));
            continue;
        }
        if let Some(first) = quote_body(logical) {
            flush_checklist(
                &mut checklist,
                &mut units,
                &mut spans,
                checklist_from,
                start,
            );
            flush_prose(
                &mut prose,
                &mut units,
                &mut spans,
                prose_from,
                start,
                projector,
                split_prose_sentences,
            );
            let mut body = vec![first.to_string()];
            while let Some(next) = lines.get(index).and_then(|line| quote_body(line)) {
                body.push(next.to_string());
                index += 1;
            }
            units.push(ContentUnit::Quote {
                units: text_units_with(&body.join("\n"), projector, split_prose_sentences, fences),
            });
            spans.push((start, index));
            continue;
        }
        let trimmed = logical.trim();
        if trimmed.is_empty() {
            flush_checklist(
                &mut checklist,
                &mut units,
                &mut spans,
                checklist_from,
                start,
            );
            continue;
        }
        if let Some(mut items) = checklist_items_with(&[logical], projector) {
            flush_prose(
                &mut prose,
                &mut units,
                &mut spans,
                prose_from,
                start,
                projector,
                split_prose_sentences,
            );
            if checklist.is_empty() {
                checklist_from = start;
            }
            checklist.append(&mut items);
            continue;
        }
        if crate::inline::is_display_math_line(trimmed) {
            flush_checklist(
                &mut checklist,
                &mut units,
                &mut spans,
                checklist_from,
                start,
            );
            flush_prose(
                &mut prose,
                &mut units,
                &mut spans,
                prose_from,
                start,
                projector,
                split_prose_sentences,
            );
            units.push(ContentUnit::Sentence {
                text: trimmed.to_string(),
                runs: projector.project(trimmed),
            });
            spans.push((start, index));
            continue;
        }
        flush_checklist(
            &mut checklist,
            &mut units,
            &mut spans,
            checklist_from,
            start,
        );
        if prose.is_empty() {
            prose_from = start;
        } else {
            prose.push(' ');
        }
        prose.push_str(trimmed);
    }

    let end = lines.len();
    flush_checklist(&mut checklist, &mut units, &mut spans, checklist_from, end);
    flush_prose(
        &mut prose,
        &mut units,
        &mut spans,
        prose_from,
        end,
        projector,
        split_prose_sentences,
    );
    // The parser rejects an unclosed card `$$`, so this tail only fires on
    // free text: the gathered lines degrade to a code block, like the
    // unterminated fence below.
    if let Some(body) = math_block.take()
        && !body.is_empty()
    {
        units.push(ContentUnit::Code { lines: body });
        spans.push((math_from, end));
    }
    // An unterminated code fence still yields its gathered lines.
    if !code.is_empty() {
        let info = code_fence.map(|(_, _, info)| info).unwrap_or_default();
        units.push(fences(&info, code, projector));
        spans.push((code_from, end));
    }
    units
        .into_iter()
        .zip(spans)
        .map(|(unit, (from, to))| SpannedUnit { unit, from, to })
        .collect()
}

pub fn front_units(front: &str) -> Option<Vec<ContentUnit>> {
    let mut projector = DisplayProjector::default();
    let units = text_units_with(front, &mut projector, true, &mut plain_fences(&[]));
    units.iter().any(is_structural).then_some(units)
}

pub(crate) fn front_units_with(
    card: &Card,
    projector: &mut DisplayProjector,
) -> Option<Vec<ContentUnit>> {
    front_text_units(card, &card.front, projector)
}

/// `text` is `card`'s masked question or one of its steps: a fence in it is
/// masked, so a diagram resolves through its parse record, not its interior.
pub(crate) fn front_text_units(
    card: &Card,
    text: &str,
    projector: &mut DisplayProjector,
) -> Option<Vec<ContentUnit>> {
    let mut records = card.answer_fences.iter();
    let by_record = card.is_blank_card();
    let mut fences = |info: &str, lines: Vec<String>, projector: &mut DisplayProjector| {
        if by_record && info.eq_ignore_ascii_case("mermaid") {
            record_fence_unit(card, lines, records.next())
        } else {
            fence_unit(info, lines, &card.resolved_diagrams, projector)
        }
    };
    let mut units = match text.split_once('\n') {
        Some((heading, question)) if by_record => {
            let mut units = vec![ContentUnit::Sentence {
                text: heading.to_string(),
                runs: projector.project(heading),
            }];
            units.extend(text_units_with(question, projector, true, &mut fences));
            units
        }
        _ => text_units_with(text, projector, true, &mut fences),
    };
    if by_record {
        strip_answer_markers(&mut units);
    }
    units.iter().any(is_structural).then_some(units)
}

fn strip_answer_markers(units: &mut [ContentUnit]) {
    use crate::inline::strip_answer_marker;
    for unit in units {
        match unit {
            ContentUnit::Sentence { text, .. } => strip_answer_marker(text),
            ContentUnit::Code { lines } => lines.iter_mut().for_each(strip_answer_marker),
            ContentUnit::Checklist { items } => {
                items
                    .iter_mut()
                    .for_each(|item| strip_answer_marker(&mut item.text));
            }
            ContentUnit::Quote { units } => strip_answer_markers(units),
            ContentUnit::Diagram { .. } | ContentUnit::Table { .. } => {}
        }
    }
}

fn is_structural(unit: &ContentUnit) -> bool {
    match unit {
        ContentUnit::Checklist { .. } | ContentUnit::Table { .. } => true,
        ContentUnit::Sentence { runs, .. } => runs
            .iter()
            .any(|run| run.math.as_ref().is_some_and(|math| math.display)),
        ContentUnit::Code { .. } | ContentUnit::Diagram { .. } | ContentUnit::Quote { .. } => true,
    }
}

fn structural_units_with(
    lines: &[String],
    projector: &mut DisplayProjector,
    mut fence_unit: impl FnMut(&str, Vec<String>, &mut DisplayProjector) -> ContentUnit,
) -> Vec<ContentUnit> {
    let mut units = Vec::new();
    let mut open: Option<(char, usize, String)> = None;
    let mut interior: Vec<String> = Vec::new();
    let mut math_block: Option<Vec<String>> = None;
    for line in lines {
        if let Some(body) = math_block.as_mut() {
            if line.trim() == "$$" {
                let source = std::mem::take(body).join("\n");
                math_block = None;
                if !source.trim().is_empty() {
                    units.push(ContentUnit::Sentence {
                        runs: projector.project_display_math(&source),
                        text: source,
                    });
                }
            } else {
                body.push(line.clone());
            }
            continue;
        }
        match (open.as_ref(), fence_marker(line)) {
            (Some((ch, len, _)), Some(_))
                if crate::parser::closes_fence(line.trim_start(), *ch, *len) =>
            {
                let (_, _, info) = open.take().expect("matched Some above");
                units.push(fence_unit(&info, std::mem::take(&mut interior), projector));
            }
            (Some(_), _) => interior.push(line.clone()),
            (None, Some((marker, run))) => {
                open = Some((marker, run, fence_info(line, marker).to_string()));
            }
            (None, None) if line.trim() == "$$" => math_block = Some(Vec::new()),
            (None, None) => {}
        }
    }
    if !interior.is_empty() {
        units.push(ContentUnit::Code { lines: interior });
    }
    units
}

/// Topic prose is never a diagram: nothing freezes a topic's fence, so
/// there is no record to resolve a mermaid body against and it stays code.
/// Math fences and closed nonempty bare-math blocks need no record.
pub(crate) fn topic_units(lines: &[String]) -> Vec<ContentUnit> {
    let mut projector = DisplayProjector::default();
    structural_units_with(lines, &mut projector, |info, lines, projector| {
        fence_unit(info, lines, &[], projector)
    })
}

fn record_fence_unit(
    card: &Card,
    lines: Vec<String>,
    record: Option<&crate::card::AnswerFence>,
) -> ContentUnit {
    if let Some(record) = record
        && let Some(resolved) = card
            .resolved_diagrams
            .iter()
            .find(|d| d.fingerprint == record.fingerprint)
    {
        if record.spans.is_empty() {
            return ContentUnit::Diagram {
                src: resolved.png.display().to_string(),
                width: resolved.geometry.logical_width,
                height: resolved.geometry.logical_height,
                // The record's interior, not the displayed lines: the
                // authored source is what was frozen and rendered.
                alt: record.interior.to_string(),
                regions: Vec::new(),
                revealed_alt: None,
            };
        }
        if let Some(unit) = masked_diagram_unit(card, record, resolved) {
            return unit;
        }
    }
    ContentUnit::Code { lines }
}

/// The masked projection: every span in the fence must validate and bind
/// (complete-label-only), or the whole fence stays the masked-source code
/// unit for this card; a partial diagram would mask the wrong thing.
fn masked_diagram_unit(
    card: &Card,
    record: &crate::card::AnswerFence,
    resolved: &crate::card::ResolvedDiagram,
) -> Option<ContentUnit> {
    use crate::{
        parser::region::RegionKind,
        review::{RegionRole, RegionView},
    };

    let geometry = &resolved.geometry;
    crate::diagram::validate_label_sources(geometry, &record.interior).ok()?;
    let asked: Vec<usize> = match &card.region {
        None => Vec::new(),
        Some(crate::card::RegionSlot::Single { line, .. }) => vec![*line],
        Some(crate::card::RegionSlot::Group { members, .. }) => {
            members.iter().map(|member| member.line).collect()
        }
    };
    let covers_reveal = crate::review::covers_reveal(card);
    // label index -> (role, reveal) for every bound span; a label bound
    // twice cannot happen (spans never overlap, ranges never overlap).
    let mut bound: Vec<(usize, RegionRole, bool)> = Vec::new();
    for span in &record.spans {
        let index = crate::diagram::bind_span(geometry, span.line, span.start, span.end).ok()?;
        let kind = card
            .span_regions
            .iter()
            .find(|region| region.line == span.line)
            .map(|region| region.kind)?;
        let (role, reveal) = match kind {
            RegionKind::Cover => (RegionRole::Cover, covers_reveal),
            RegionKind::Blank if asked.contains(&span.line) => (RegionRole::Asked, true),
            RegionKind::Blank => (RegionRole::Mask, false),
        };
        bound.push((index, role, reveal));
    }
    let masked = |index: usize| bound.iter().any(|(bound_index, ..)| *bound_index == index);
    let revealed = |index: usize| {
        bound
            .iter()
            .any(|(bound_index, role, _)| *bound_index == index && *role == RegionRole::Asked)
    };
    // The accessible text is the RENDERED label inventory in reading order
    // (box y, then x), never the source: source ids can spell out a masked
    // label's text.
    let mut order: Vec<usize> = (0..geometry.labels.len()).collect();
    order.sort_by_key(|&index| {
        let bounds = &geometry.labels[index].bounds;
        (bounds.y, bounds.x)
    });
    let inventory = |shows: &dyn Fn(usize) -> bool| {
        let entries: Vec<&str> = order
            .iter()
            .map(|&index| {
                if shows(index) {
                    geometry.labels[index].text.as_str()
                } else {
                    "…"
                }
            })
            .collect();
        format!("diagram labels: {}", entries.join(", "))
    };
    let regions = bound
        .iter()
        .map(|&(index, role, reveal_on_answer)| {
            let bounds = &geometry.labels[index].bounds;
            RegionView {
                role,
                reveal_on_answer,
                x: f64::from(bounds.x),
                y: f64::from(bounds.y),
                width: f64::from(bounds.width),
                height: f64::from(bounds.height),
                unit: "px".to_string(),
            }
        })
        .collect();
    Some(ContentUnit::Diagram {
        src: resolved.png.display().to_string(),
        width: geometry.logical_width,
        height: geometry.logical_height,
        alt: inventory(&|index| !masked(index)),
        regions,
        revealed_alt: Some(inventory(&|index| !masked(index) || revealed(index))),
    })
}

pub(crate) fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let ch = if trimmed.starts_with("```") {
        '`'
    } else if trimmed.starts_with("~~~") {
        '~'
    } else {
        return None;
    };
    Some((ch, trimmed.chars().take_while(|c| *c == ch).count()))
}

pub(crate) fn fence_info(line: &str, marker: char) -> &str {
    line.trim_start().trim_start_matches(marker).trim()
}

fn flush_checklist(
    checklist: &mut Vec<ChecklistItem>,
    units: &mut Vec<ContentUnit>,
    spans: &mut Vec<(usize, usize)>,
    from: usize,
    to: usize,
) {
    if !checklist.is_empty() {
        units.push(ContentUnit::Checklist {
            items: std::mem::take(checklist),
        });
        spans.push((from, to));
    }
}

fn flush_prose(
    prose: &mut String,
    units: &mut Vec<ContentUnit>,
    spans: &mut Vec<(usize, usize)>,
    from: usize,
    to: usize,
    projector: &mut DisplayProjector,
    split_prose_sentences: bool,
) {
    let chunks = if split_prose_sentences {
        split_sentences(prose)
    } else if prose.trim().is_empty() {
        Vec::new()
    } else {
        vec![prose.trim().to_string()]
    };
    for sentence in chunks {
        if !sentence.is_empty() {
            let runs = projector.project(&sentence);
            units.push(ContentUnit::Sentence {
                text: sentence,
                runs,
            });
            spans.push((from, to));
        }
    }
    prose.clear();
}

pub fn split_sentences(text: &str) -> Vec<String> {
    use unicode_segmentation::UnicodeSegmentation;
    let masked = mask_code_and_math(text);
    let mut sentences: Vec<String> = Vec::new();
    for (start, piece) in masked.split_sentence_bound_indices() {
        let sentence = text[start..start + piece.len()].trim();
        if sentence.is_empty() {
            continue;
        }
        match sentences.last_mut() {
            Some(previous)
                if !sentence.chars().any(char::is_alphanumeric)
                    || continues_after_quoted_mark(previous, sentence) =>
            {
                previous.push(' ');
                previous.push_str(sentence);
            }
            _ => sentences.push(sentence.to_string()),
        }
    }
    sentences
}

fn continues_after_quoted_mark(previous: &str, next: &str) -> bool {
    let closed = previous.trim_end_matches(['"', '\'', '”', '“', '’', '‘', '»', ')', ']']);
    if closed.len() == previous.len() || !closed.ends_with(['?', '!']) {
        return false;
    }
    let first_word = next.split_whitespace().next().unwrap_or_default();
    let next_is_lowercase = first_word.chars().next().is_some_and(char::is_lowercase)
        && !first_word.chars().any(char::is_uppercase);
    next_is_lowercase || quotes_a_fragment(closed)
}

fn quotes_a_fragment(closed: &str) -> bool {
    closed
        .char_indices()
        .rev()
        .find(|&(at, mark)| match mark {
            '"' | '„' | '“' | '«' | '‘' | '‚' => true,
            '\'' => !closed[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric),
            _ => false,
        })
        .and_then(|(opener, _)| closed[opener..].chars().nth(1))
        .is_some_and(char::is_lowercase)
}

fn mask_code_and_math(text: &str) -> String {
    let mut protected = vec![false; text.chars().count()];
    for piece in crate::inline::line_pieces(text) {
        if piece.code || piece.math {
            for (&start, &end) in piece.starts.iter().zip(&piece.ends) {
                protected[start..end].fill(true);
            }
        }
    }
    text.chars()
        .zip(protected)
        .map(|(ch, inside)| {
            if inside && !ch.is_alphanumeric() && !ch.is_whitespace() {
                "_".repeat(ch.len_utf8())
            } else {
                ch.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::card::AnswerSpace;

    #[test]
    fn every_rendered_type_refuses_an_unknown_field_and_reads_a_known_one() {
        fn check<T: serde::de::DeserializeOwned + Serialize>(row: &str, value: &T) {
            let json = serde_json::to_value(value).unwrap();
            assert!(
                serde_json::from_value::<T>(json.clone()).is_ok(),
                "control {row}: {json} did not read"
            );
            let mut extended = json;
            extended["extra"] = true.into();
            assert!(
                serde_json::from_value::<T>(extended.clone()).is_err(),
                "row {row}: {extended} was accepted"
            );
        }
        let run = crate::inline::InlineRun {
            text: "t".into(),
            ..Default::default()
        };
        check(
            "ContentUnit",
            &ContentUnit::Sentence {
                text: "t".into(),
                runs: vec![run.clone()],
            },
        );
        check("InlineRun", &run);
        check(
            "MathView",
            &crate::math::MathView {
                display: false,
                svg: None,
                error: None,
            },
        );
        check(
            "ChecklistItem",
            &ChecklistItem {
                checked: true,
                text: "t".into(),
                runs: vec![run],
            },
        );
        check(
            "RegionView",
            &crate::review::RegionView {
                role: crate::review::RegionRole::Asked,
                reveal_on_answer: true,
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
                unit: "px".into(),
            },
        );
    }

    fn note_units(card: &Card) -> Vec<ContentUnit> {
        note_views(card)
            .into_iter()
            .next()
            .map(|note| note.units)
            .unwrap_or_default()
    }

    fn card_with_note(note: &str) -> Card {
        Card::plain(
            Arc::from("s.txt"),
            "front".to_string(),
            vec!["back".to_string()],
            vec![crate::card::Note::plain(note.to_string())],
            1,
        )
    }

    fn sentence(text: &str) -> ContentUnit {
        ContentUnit::Sentence {
            text: text.into(),
            runs: crate::inline::parse_inline(text),
        }
    }

    /// A note body is split into one paragraph per sentence by every client, so
    /// a break in the wrong place is visible as a paragraph gap mid-sentence.
    #[test]
    fn law_a_note_body_breaks_only_where_a_sentence_really_ends() {
        let cases = [
            (
                "lighter inclusion structure (e.g. a Merkle path) was considered.",
                1,
            ),
            ("The first value, i.e. m[\"k\"][0].", 1),
            ("See Fig. 4 for the layout.", 1),
            ("Version 1.2.3 is pinned.", 1),
            ("The file src/deck.rs holds it.", 1),
            ("One sentence with no terminator", 1),
            ("First one. Second one.", 2),
            ("Is it due? Then it shows. Otherwise not!", 3),
            ("Pin it with `pin!` before the loop.", 1),
            (
                "Use `tokio::pin!(sleep)` and `() = &mut sleep` in `select!` here.",
                1,
            ),
            ("A span `a. B? C!` stays whole. The next one splits.", 2),
            ("First one. `Sleep` starts the second.", 2),
            ("Math $n! = 1$ stays whole. Then a second.", 2),
            ("Café `é!。` stays whole. Then a second.", 2),
            ("Use `pin!`\non the next line.", 1),
            ("Escaped \\`not code!\\` Then a second.", 2),
            ("✅", 1),
            ("A complete note. ...", 1),
            ("Use `code`. )", 1),
            (
                "No runtime \"is it set yet?\" flag is needed, so it costs nothing.",
                1,
            ),
            ("No runtime “is it set yet?” flag is needed.", 1),
            ("He shouted \"stop!\" and left. Then silence.", 2),
            ("Ask (why?) before you answer.", 1),
            ("Is it \"Done?\" Then it shows.", 2),
            ("Is it \"done?\" Then it shows.", 1),
            ("He asked \"Why?\" eBay answered.", 2),
            ("Kein Laufzeit-„schon gesetzt?“ Flag ist nötig.", 1),
            ("Er rief „halt!“ und ging. Dann Stille.", 2),
            ("The 'ready?' API flag is required.", 1),
            ("The ‘ready?’ API flag is required.", 1),
            ("Don't ask 'Why?' Then it works.", 2),
            ("The ‚ready?‘ API flag is required.", 1),
            ("The ('ready?') API flag is required.", 1),
            ("The so-called -'ready?' API flag is required.", 1),
            ("Why? iter() is lazy.", 2),
        ];
        for (body, expected) in cases {
            let units = note_units(&card_with_note(body));
            assert_eq!(
                expected,
                units.len(),
                "note {body:?} produced {} units: {units:?}",
                units.len()
            );
        }
    }

    #[test]
    fn a_bare_blockquote_run_is_one_quote_unit_carrying_its_own_units() {
        let mut projector = DisplayProjector::default();
        let lines = vec![
            "the answer".to_string(),
            "> a quoted passage".to_string(),
            "> its second line".to_string(),
        ];

        assert_eq!(
            vec![
                sentence("the answer"),
                ContentUnit::Quote {
                    units: vec![sentence("a quoted passage its second line")],
                },
            ],
            answer_units_with(&lines, &mut projector, &[]),
            "the run is one block, the marker never renders, and the quote's own \
             prose joins as prose does anywhere else"
        );
    }

    #[test]
    fn a_quoted_task_list_is_a_quote_containing_a_checklist() {
        assert_eq!(
            Some(vec![ContentUnit::Quote {
                units: vec![ContentUnit::Checklist {
                    items: vec![
                        ChecklistItem {
                            checked: true,
                            text: "keep".into(),
                            runs: crate::inline::parse_inline("keep"),
                        },
                        ChecklistItem {
                            checked: false,
                            text: "drop".into(),
                            runs: crate::inline::parse_inline("drop"),
                        },
                    ],
                }],
            }]),
            front_units("> - [x] keep\n> - [ ] drop"),
        );
    }

    /// The typed target reads the block flags and the display reads the
    /// units. They are built from one scan, and this pins that they stay so.
    #[test]
    fn the_typed_target_and_the_display_agree_on_what_one_block_is() {
        let rows: Vec<(Vec<&str>, bool, &str)> = vec![
            (vec!["plain"], false, "no block at all"),
            (vec!["a", "> q"], true, "a bare quote run after prose"),
            (vec!["> q", "> r"], true, "a quote run of two lines"),
            (
                vec!["| a | b |", "| --- | --- |", "| 1 | 2 |"],
                true,
                "a table is a block too",
            ),
            (
                vec!["```text", "> q", "```"],
                false,
                "a fence's interior is source",
            ),
            (
                vec!["```text", "| a | b |", "| --- | --- |", "```"],
                false,
                "a fenced table is source",
            ),
            (vec!["$$", "> q", "$$"], false, "display math is source"),
        ];
        for (lines, expected, why) in rows {
            let owned: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
            let mut projector = DisplayProjector::default();
            let units = answer_units_with(&owned, &mut projector, &[]);
            let has_block_unit = units
                .iter()
                .any(|unit| matches!(unit, ContentUnit::Quote { .. } | ContentUnit::Table { .. }));
            let card = parsed(&owned.join("\n"));
            let flagged = card_block_flags(&card, crate::card::AnswerSpace::Authored)
                .iter()
                .any(|blocked| *blocked);
            assert_eq!(expected, has_block_unit, "{why}: display units");
            assert_eq!(
                expected, flagged,
                "{why}: the typed target reads the same lines"
            );
        }
    }

    fn parsed(back: &str) -> Card {
        crate::parser::parse_str("t.md", &format!("## q\n{back}\n"))
            .unwrap()
            .remove(0)
    }

    type Span = (&'static str, usize, usize);

    fn spans(steps: &[AnswerStep]) -> Vec<Span> {
        steps
            .iter()
            .map(|step| match step {
                AnswerStep::Line { back_from, back_to } => ("line", *back_from, *back_to),
                AnswerStep::Quote {
                    back_from, back_to, ..
                } => ("quote", *back_from, *back_to),
                AnswerStep::Table {
                    back_from, back_to, ..
                } => ("table", *back_from, *back_to),
            })
            .collect()
    }

    type StepRow = (&'static str, Vec<Span>, &'static str);

    fn step_rows() -> Vec<StepRow> {
        vec![
            ("plain", vec![("line", 0, 1)], "no quotation at all"),
            (
                "a\n> q",
                vec![("line", 0, 1), ("quote", 1, 2)],
                "a quotation last",
            ),
            (
                "> q\n> r\nb",
                vec![("quote", 0, 2), ("line", 2, 3)],
                "a quotation first, spanning two lines",
            ),
            (
                "a\n> q\n> r\nb",
                vec![("line", 0, 1), ("quote", 1, 3), ("line", 3, 4)],
                "a quotation between prose",
            ),
            (
                "a\n> q\nb\n> r",
                vec![
                    ("line", 0, 1),
                    ("quote", 1, 2),
                    ("line", 2, 3),
                    ("quote", 3, 4),
                ],
                "two quotations do not merge across the prose between them",
            ),
            (
                "a\n| h | i |\n| --- | --- |\n| 1 | 2 |\nb",
                vec![("line", 0, 1), ("table", 1, 4), ("line", 4, 5)],
                "a table between prose is one step",
            ),
            (
                "```text\n> q\n```",
                vec![("line", 0, 1), ("line", 1, 2), ("line", 2, 3)],
                "a fence's interior is source, never quotation",
            ),
        ]
    }

    #[test]
    fn a_block_run_is_one_step_wherever_it_sits() {
        for (back, expected, why) in step_rows() {
            let card = parsed(back);
            let mut projector = DisplayProjector::default();
            assert_eq!(
                expected,
                spans(&card_answer_steps(
                    &card,
                    &mut projector,
                    AnswerSpace::Displayed
                )),
                "{why}"
            );
        }
    }

    #[test]
    fn every_unit_span_is_ordered_in_bounds_and_never_overlaps() {
        let cases = [
            "just prose",
            "one\ntwo",
            "| a | b |\n| --- | --- |\n| 1 | 2 |",
            "lead in\n| a | b |\n| --- | --- |\n| 1 | 2 |\ntrail",
            "> quoted\n> still quoted\nplain after",
            "```\n| not | a table |\n```",
            "- [x] one\n- [ ] two",
            "$$\nx = 1\n$$",
            "",
        ];
        for text in cases {
            let mut projector = DisplayProjector::default();
            let spanned = text_units_spanned(text, &mut projector, false, &mut plain_fences(&[]));
            let line_count = text.lines().count();
            let mut previous_end = 0;
            for unit in &spanned {
                assert!(
                    unit.from < unit.to,
                    "an empty span claims no line: {text:?} {:?}..{:?}",
                    unit.from,
                    unit.to
                );
                assert!(
                    unit.from >= previous_end,
                    "spans must not overlap or go backwards in {text:?}: {:?} after end {previous_end}",
                    unit.from
                );
                assert!(
                    unit.to <= line_count,
                    "a span must stay inside the input in {text:?}: {:?} > {line_count}",
                    unit.to
                );
                previous_end = unit.to;
            }
        }
    }

    // Every arrangement of a small line alphabet up to four lines, over the
    // domain the span consumers actually read: a block unit in an answer a
    // deck can hold. The parser is the gate rather than a hand-written
    // filter. Code and math spans are deliberately out of scope, and
    // {#renderer-math-fence-precedence} says why.
    #[test]
    fn a_block_unit_is_rebuildable_from_exactly_the_lines_its_span_claims() {
        const ALPHABET: [&str; 10] = [
            "prose",
            "more prose",
            "",
            "> quoted",
            "| a | b |",
            "| --- | --- |",
            "| 1 | 2 |",
            "```",
            "$$",
            "- [x] item",
        ];
        let mut cases: Vec<Vec<&str>> = vec![Vec::new()];
        let mut checked = 0usize;
        for _ in 0..4 {
            let mut next = Vec::new();
            for case in &cases {
                for line in ALPHABET {
                    let mut longer = case.clone();
                    longer.push(line);
                    next.push(longer);
                }
            }
            for case in &next {
                let text = case.join("\n");
                if crate::parser::parse_str("t.md", &format!("## q\n{text}\n")).is_err() {
                    continue;
                }
                let lines: Vec<&str> = text.lines().collect();
                let mut projector = DisplayProjector::default();
                for spanned in
                    text_units_spanned(&text, &mut projector, false, &mut plain_fences(&[]))
                        .into_iter()
                        .filter(|spanned| {
                            matches!(
                                spanned.unit,
                                ContentUnit::Quote { .. } | ContentUnit::Table { .. }
                            )
                        })
                {
                    // The trailing newline keeps a span that ends on a blank
                    // line: `"a\n".lines()` drops it, `"a\n\n".lines()` does not.
                    let slice = format!("{}\n", lines[spanned.from..spanned.to].join("\n"));
                    let mut alone = DisplayProjector::default();
                    let rebuilt =
                        text_units_spanned(&slice, &mut alone, false, &mut plain_fences(&[]));
                    assert_eq!(
                        1,
                        rebuilt.len(),
                        "{text:?}: lines {}..{} claim one unit, alone they build {}",
                        spanned.from,
                        spanned.to,
                        rebuilt.len()
                    );
                    assert_eq!(
                        spanned.unit, rebuilt[0].unit,
                        "{text:?}: the unit spanning {}..{} is not what those lines build alone",
                        spanned.from, spanned.to
                    );
                    checked += 1;
                }
            }
            cases = next;
        }
        assert!(
            checked > 400,
            "the sweep checked only {checked} block spans"
        );
    }

    #[test]
    fn an_accepted_math_block_keeps_a_fence_marker_as_math_source() {
        let card = parsed("$$\nx + 1\n```\n$$");
        assert_eq!(
            ["$$", "x + 1", "```", "$$"],
            card.back_for_display(),
            "the parser accepts and preserves the complete display-math block"
        );

        let mut projector = DisplayProjector::default();
        let units = answer_units_with(card.back_for_display(), &mut projector, &[]);
        assert_eq!(
            1,
            units.len(),
            "one accepted math block is one rendered unit"
        );
        let ContentUnit::Sentence { text, runs } = &units[0] else {
            panic!("accepted display math must not degrade to code: {units:?}");
        };
        assert_eq!("x + 1\n```", text);
        assert_eq!(1, runs.len());
        assert!(runs[0].math.as_ref().is_some_and(|math| math.display));
    }

    #[test]
    fn a_table_run_is_one_span_over_its_header_delimiter_and_rows() {
        let mut projector = DisplayProjector::default();
        let spanned = text_units_spanned(
            "lead in\n| a | b |\n| --- | --- |\n| 1 | 2 |\n| 3 | 4 |\ntrail",
            &mut projector,
            false,
            &mut plain_fences(&[]),
        );
        let table: Vec<_> = spanned
            .iter()
            .filter(|unit| matches!(unit.unit, ContentUnit::Table { .. }))
            .collect();
        assert_eq!(1, table.len(), "one table, one unit");
        assert_eq!(
            (1, 5),
            (table[0].from, table[0].to),
            "the span covers header, delimiter, and both rows, and nothing else"
        );
    }

    #[test]
    fn answer_steps_cover_the_displayed_back_exactly_once() {
        for (back, _, why) in step_rows() {
            let card = parsed(back);
            let mut projector = DisplayProjector::default();
            let steps = card_answer_steps(&card, &mut projector, AnswerSpace::Displayed);
            let mut next = 0;
            for (kind, from, to) in spans(&steps) {
                assert_eq!(next, from, "{why}: {kind} starts where the last step ended");
                assert!(from < to, "{why}: {kind} spans at least one line");
                next = to;
            }
            assert_eq!(
                card.back_for_display().len(),
                next,
                "{why}: the steps reach the end of the displayed back"
            );
        }
    }

    #[test]
    fn a_quote_step_carries_the_quotation_units_not_its_marker_lines() {
        let card = parsed("the answer\n> a quoted passage\n> its second line");
        let mut projector = DisplayProjector::default();
        let steps = card_answer_steps(&card, &mut projector, AnswerSpace::Displayed);

        assert_eq!(
            vec![
                AnswerStep::Line {
                    back_from: 0,
                    back_to: 1
                },
                AnswerStep::Quote {
                    back_from: 1,
                    back_to: 3,
                    units: vec![sentence("a quoted passage its second line")],
                },
            ],
            steps,
            "the marker never reaches a client, and the run joins as prose does"
        );
    }

    #[test]
    fn a_blank_span_that_is_a_greater_than_sign_is_a_gradeable_line() {
        let card = parsed("left > right\n<!-- blank: span hidden=\">\" boundary=char b:a1b2c3 -->");
        assert!(card.is_blank_card(), "the fixture is a blank card");
        let mut projector = DisplayProjector::default();

        assert_eq!(
            vec![("line", 0, 1)],
            spans(&card_answer_steps(
                &card,
                &mut projector,
                AnswerSpace::Displayed
            )),
            "a hidden span is exact text to reproduce, never quotation syntax"
        );
    }

    #[test]
    fn answer_steps_follow_the_displayed_back_when_a_reshape_replaced_it() {
        let mut card = parsed("one authored line");
        card.display_back = Some(vec![
            "reshaped prose".to_string(),
            "> a quotation the author never wrote".to_string(),
        ]);
        let mut projector = DisplayProjector::default();

        assert_eq!(
            vec![("line", 0, 1), ("quote", 1, 2)],
            spans(&card_answer_steps(
                &card,
                &mut projector,
                AnswerSpace::Displayed
            )),
            "a reshape replaces the answer on every surface, so it decides the steps"
        );
    }

    #[test]
    fn no_note_yields_no_units() {
        let card = Card::plain(
            Arc::from("s.txt"),
            "f".into(),
            vec!["b".into()],
            Vec::new(),
            1,
        );
        assert!(note_units(&card).is_empty());
    }

    #[test]
    fn checklist_items_preserve_the_authored_state_and_text() {
        assert_eq!(
            Some(vec![ChecklistItem {
                checked: true,
                text: "keep this".into(),
                runs: crate::inline::parse_inline("keep this"),
            }]),
            checklist_items(&["- [x] keep this"])
        );
    }

    #[test]
    fn prose_splits_into_sentences() {
        let units = note_units(&card_with_note("First one. Second one."));
        assert_eq!(units, vec![sentence("First one."), sentence("Second one.")]);
    }

    #[test]
    fn hard_wrapped_prose_joins_before_splitting() {
        let units = note_units(&card_with_note("A sentence spread\nacross two lines."));
        assert_eq!(units, vec![sentence("A sentence spread across two lines.")]);
    }

    #[test]
    fn ordinary_answer_units_join_authored_soft_wraps() {
        let mut projector = DisplayProjector::default();
        let lines = vec![
            "`state::open_store` loads the initialized deck, requires its".to_string(),
            "stable deck ID, and opens the document.".to_string(),
        ];
        assert_eq!(
            answer_units_with(&lines, &mut projector, &[]),
            vec![sentence(
                "`state::open_store` loads the initialized deck, requires its stable deck ID, and opens the document."
            )]
        );
    }

    #[test]
    fn display_math_line_flushes_surrounding_prose() {
        let units = note_units(&card_with_note("Before.\n$$x^2$$\nAfter."));
        assert_eq!(units.len(), 3);
        assert_eq!(units[0], sentence("Before."));
        let ContentUnit::Sentence { text, runs } = &units[1] else {
            panic!("display math should be a sentence unit");
        };
        assert_eq!(text, "$$x^2$$");
        assert_eq!(runs.len(), 1);
        assert!(runs[0].math.as_ref().unwrap().display);
        assert_eq!(units[2], sentence("After."));
    }

    #[test]
    fn display_math_makes_front_units_structural() {
        let units = front_units("Before\n$$x^2$$\nAfter").unwrap();
        assert_eq!(units.len(), 3);
        let ContentUnit::Sentence { runs, .. } = &units[1] else {
            panic!("display math should be a sentence unit");
        };
        assert!(runs[0].math.as_ref().unwrap().display);
    }

    #[test]
    fn a_multi_line_dollar_block_is_one_display_math_unit() {
        let units = note_units(&card_with_note("Before.\n$$\nx^2 +\ny^2\n$$\nAfter."));
        assert_eq!(units.len(), 3, "{units:?}");
        let ContentUnit::Sentence { text, runs } = &units[1] else {
            panic!("a dollar block should be a sentence unit: {units:?}");
        };
        assert_eq!(text, "x^2 +\ny^2", "the body joins, markers drop");
        assert_eq!(runs.len(), 1);
        let math = runs[0].math.as_ref().unwrap();
        assert!(math.display);
        assert!(
            math.svg
                .as_deref()
                .is_some_and(|svg| svg.starts_with("<svg"))
        );
        assert_eq!(units[2], sentence("After."));
    }

    #[test]
    fn a_multi_line_dollar_body_stays_inert_to_card_markup() {
        let deck = crate::parser::parse(
            "math",
            "## Why is the square positive?\n$$\nx^2\n\n> 0\n$$\n",
        )
        .unwrap();
        let card = &deck.cards[0];
        let mut projector = DisplayProjector::default();
        let units = answer_units_with(&card.back, &mut projector, &[]);
        let [ContentUnit::Sentence { text, runs }] = units.as_slice() else {
            panic!("the complete formula must stay one display unit: {units:?}");
        };
        assert_eq!(
            text, "x^2\n\n> 0",
            "blank and greater-than lines are verbatim math source"
        );
        assert!(runs[0].math.as_ref().is_some_and(|math| math.display));
        assert_eq!(
            card.only_note(),
            None,
            "a greater-than line inside display math must not become a card note"
        );
    }

    #[test]
    fn an_empty_dollar_pair_emits_no_unit() {
        let units = note_units(&card_with_note("Before.\n$$\n$$\nAfter."));
        assert_eq!(
            units,
            vec![sentence("Before."), sentence("After.")],
            "two markers with no content show nothing"
        );
    }

    #[test]
    fn a_dollar_line_inside_a_fence_stays_code() {
        let units = note_units(&card_with_note("```\n$$\nx^2\n$$\n```"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["$$".into(), "x^2".into(), "$$".into()]
            }]
        );
    }

    #[test]
    fn an_unterminated_dollar_block_in_free_text_degrades_to_code() {
        let units = note_units(&card_with_note("$$\nx^2"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["x^2".into()]
            }],
            "only free text can reach this: the parser rejects an unclosed card opener"
        );
    }

    #[test]
    fn a_math_fence_is_one_display_math_unit() {
        let units = note_units(&card_with_note(
            "Before.\n```math\nx^2 + y^2\n= z^2\n```\nAfter.",
        ));
        assert_eq!(units.len(), 3, "{units:?}");
        let ContentUnit::Sentence { text, runs } = &units[1] else {
            panic!("a math fence should be a sentence unit: {units:?}");
        };
        assert_eq!(text, "x^2 + y^2\n= z^2", "the body joins as one source");
        assert_eq!(runs.len(), 1);
        let math = runs[0].math.as_ref().unwrap();
        assert!(math.display);
        assert!(
            math.svg
                .as_deref()
                .is_some_and(|svg| svg.starts_with("<svg")),
            "a multi-line body still renders: {math:?}"
        );
        assert_eq!(units[2], sentence("After."));
    }

    #[test]
    fn a_math_fence_body_is_source_not_dollar_scanned() {
        let units = note_units(&card_with_note("```math\n$x^2$\n```"));
        let ContentUnit::Sentence { text, runs } = &units[0] else {
            panic!("expected a sentence unit: {units:?}");
        };
        assert_eq!(text, "$x^2$", "dollars in the body stay source");
        assert_eq!(runs[0].text, "$x^2$");
        assert!(runs[0].math.as_ref().unwrap().display);
    }

    #[test]
    fn an_empty_math_fence_stays_a_code_block() {
        for note in ["```math\n```", "```math\n   \n```"] {
            let units = note_units(&card_with_note(note));
            assert!(
                matches!(units.as_slice(), [ContentUnit::Code { .. }]),
                "{note}: {units:?}"
            );
        }
    }

    #[test]
    fn a_math_fence_makes_front_units_structural() {
        let units = front_units("Ready?\n```math\nx^2\n```").unwrap();
        assert_eq!(units.len(), 2, "{units:?}");
        let ContentUnit::Sentence { runs, .. } = &units[1] else {
            panic!("expected the math unit: {units:?}");
        };
        assert!(runs[0].math.as_ref().unwrap().display);
    }

    #[test]
    fn a_bare_table_becomes_one_aligned_table_unit() {
        let units = note_units(&card_with_note(
            "before\n| h1 | h2 |\n|:---|---:|\n| **a** | b |\n| c |\ntail",
        ));
        assert_eq!(3, units.len(), "{units:?}");
        let ContentUnit::Table {
            aligns,
            header,
            rows,
        } = &units[1]
        else {
            panic!("the pipe block is a table unit: {units:?}");
        };
        assert_eq!(&[CellAlign::Left, CellAlign::Right], aligns.as_slice());
        assert_eq!(
            vec!["h1", "h2"],
            header
                .iter()
                .map(|runs| runs.iter().map(|run| run.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
        );
        assert_eq!(2, rows.len(), "{rows:?}");
        assert!(
            rows[0][0].iter().any(|run| run.bold),
            "cell text renders inline styling: {rows:?}"
        );
        assert_eq!(
            2,
            rows[1].len(),
            "a short row pads to the header width: {rows:?}"
        );
        assert!(rows[1][1].is_empty(), "the padded cell is empty: {rows:?}");
        assert!(
            matches!(&units[2], ContentUnit::Sentence { text, .. } if text == "tail"),
            "prose resumes after the table: {units:?}"
        );
    }

    #[test]
    fn a_pipe_line_without_a_delimiter_row_stays_prose() {
        let units = note_units(&card_with_note("| not | a table |\njust prose"));
        assert!(
            units
                .iter()
                .all(|unit| matches!(unit, ContentUnit::Sentence { .. })),
            "{units:?}"
        );
    }

    #[test]
    fn a_table_inside_a_fence_stays_code() {
        let units = note_units(&card_with_note("```\n| a | b |\n|---|---|\n```"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["| a | b |".into(), "|---|---|".into()]
            }]
        );
    }

    #[test]
    fn a_mismatched_delimiter_width_is_not_a_table() {
        let units = note_units(&card_with_note("| a | b |\n|---|\nafter"));
        assert!(
            units
                .iter()
                .all(|unit| matches!(unit, ContentUnit::Sentence { .. })),
            "{units:?}"
        );
    }

    #[test]
    fn a_nested_fence_is_one_note_code_unit_to_its_matching_closer() {
        let units = note_units(&card_with_note("````\n```\ncode\n```\n````"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["```".into(), "code".into(), "```".into()]
            }]
        );
    }

    #[test]
    fn a_fence_shaped_content_line_with_info_does_not_close_the_fence() {
        let units = note_units(&card_with_note("````\n````rust\n$x$\n````"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["````rust".into(), "$x$".into()]
            }]
        );
    }

    #[test]
    fn dollars_in_fenced_code_never_render_as_math() {
        for fence in ["```", "~~~"] {
            let note = format!("{fence}\n$x^2$\n{fence}");
            let units = note_units(&card_with_note(&note));
            assert_eq!(
                units,
                vec![ContentUnit::Code {
                    lines: vec!["$x^2$".into()]
                }]
            );
        }
    }

    #[test]
    fn front_units_are_some_only_when_a_task_list_is_present() {
        assert_eq!(None, front_units("What is the capital of France?"));
        let units = front_units("Given this list:\n- [x] keep\n- [ ] drop").unwrap();
        assert_eq!(
            units,
            vec![
                ContentUnit::Sentence {
                    text: "Given this list:".into(),
                    runs: crate::inline::parse_inline("Given this list:"),
                },
                ContentUnit::Checklist {
                    items: vec![
                        ChecklistItem {
                            checked: true,
                            text: "keep".into(),
                            runs: crate::inline::parse_inline("keep"),
                        },
                        ChecklistItem {
                            checked: false,
                            text: "drop".into(),
                            runs: crate::inline::parse_inline("drop"),
                        },
                    ],
                },
            ]
        );
    }

    #[test]
    fn a_task_list_note_becomes_a_checklist_unit() {
        let units = note_units(&card_with_note("Recall:\n- [x] do this\n- [ ] not that"));
        assert_eq!(
            units,
            vec![
                ContentUnit::Sentence {
                    text: "Recall:".into(),
                    runs: crate::inline::parse_inline("Recall:"),
                },
                ContentUnit::Checklist {
                    items: vec![
                        ChecklistItem {
                            checked: true,
                            text: "do this".into(),
                            runs: crate::inline::parse_inline("do this"),
                        },
                        ChecklistItem {
                            checked: false,
                            text: "not that".into(),
                            runs: crate::inline::parse_inline("not that"),
                        },
                    ],
                },
            ]
        );
    }

    #[test]
    fn code_block_is_verbatim() {
        let note = "Intro here.\n```\nfn main() {\n    let x = 1;\n}\n```";
        let units = note_units(&card_with_note(note));
        assert_eq!(
            units,
            vec![
                sentence("Intro here."),
                ContentUnit::Code {
                    lines: vec!["fn main() {".into(), "    let x = 1;".into(), "}".into(),]
                },
            ]
        );
    }

    #[test]
    fn prose_after_code_is_its_own_unit() {
        let note = "```\ncode\n```\nAfter the block.";
        let units = note_units(&card_with_note(note));
        assert_eq!(
            units,
            vec![
                ContentUnit::Code {
                    lines: vec!["code".into()]
                },
                sentence("After the block."),
            ]
        );
    }

    #[test]
    fn unterminated_fence_still_yields_code() {
        let units = note_units(&card_with_note("```\nlonely line"));
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["lonely line".into()]
            }]
        );
    }

    #[test]
    fn period_in_number_does_not_split() {
        let units = note_units(&card_with_note("See section 2.1 for details."));
        assert_eq!(units, vec![sentence("See section 2.1 for details.")]);
    }

    #[test]
    fn note_units_serialize_as_the_documented_wire_shape() {
        let units = vec![
            ContentUnit::Sentence {
                text: "One owner.".into(),
                runs: crate::inline::parse_inline("One owner."),
            },
            ContentUnit::Code {
                lines: vec!["let s;".into()],
            },
            ContentUnit::Checklist {
                items: vec![ChecklistItem {
                    checked: true,
                    text: "Own it".into(),
                    runs: crate::inline::parse_inline("**Own** it"),
                }],
            },
        ];
        assert_eq!(
            serde_json::json!([
                {"kind": "sentence", "text": "One owner.", "runs": [{"text": "One owner."}]},
                {"kind": "code", "lines": ["let s;"]},
                {"kind": "checklist", "items": [{
                    "checked": true,
                    "text": "Own it",
                    "runs": [{"text": "Own", "bold": true}, {"text": " it"}]
                }]},
            ]),
            serde_json::to_value(&units).unwrap()
        );
    }

    #[test]
    fn a_resolved_mermaid_fence_becomes_a_diagram_unit_in_its_own_slot() {
        let source = "flowchart LR\n A-->B";
        let text = "before\n```mermaid\nflowchart LR\n A-->B\n```\nafter";
        let mut projector = DisplayProjector::default();
        let units = text_units_with(
            text,
            &mut projector,
            false,
            &mut plain_fences(&resolved(source)),
        );
        assert_eq!(3, units.len(), "{units:?}");
        assert!(matches!(&units[0], ContentUnit::Sentence { text, .. } if text == "before"));
        let ContentUnit::Diagram {
            src,
            width,
            height,
            alt,
            ..
        } = &units[1]
        else {
            panic!("the fence slot holds the diagram: {units:?}");
        };
        assert_eq!("/ws/assets/deck-x/asset-aa.png", src);
        assert_eq!(
            (&188, &114),
            (width, height),
            "logical, not raster, dimensions"
        );
        assert_eq!(source, alt, "the fence source is the accessible text");
        assert!(matches!(&units[2], ContentUnit::Sentence { text, .. } if text == "after"));
    }

    #[test]
    fn a_topic_fence_closes_only_on_its_own_marker() {
        let lines: Vec<String> = ["```", "~~~", "text", "```"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec!["~~~".into(), "text".into()]
            }],
            topic_units(&lines),
            "a tilde run never closes a backtick fence"
        );
    }

    #[test]
    fn a_topic_fence_shaped_line_with_info_stays_inside() {
        let lines: Vec<String> = ["````", "````rust", "x", "````"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec!["````rust".into(), "x".into()]
            }],
            topic_units(&lines),
            "an info-carrying line is content, not a closer"
        );
    }

    #[test]
    fn a_tutor_answer_fence_is_one_code_unit() {
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec![
                    "fn answer() {".into(),
                    "    println!(\"yes\");".into(),
                    "}".into()
                ]
            }],
            tutor_answer_units("```rust\nfn answer() {\n    println!(\"yes\");\n}\n```")
        );
    }

    #[test]
    fn a_tutor_answer_mermaid_fence_stays_code_without_a_frozen_asset() {
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec!["flowchart LR".into(), " A-->B".into()]
            }],
            tutor_answer_units("```mermaid\nflowchart LR\n A-->B\n```")
        );
    }

    #[test]
    fn tutor_answer_backticks_are_an_inline_code_run() {
        let units = tutor_answer_units("Call `drop(value)` explicitly.");
        let [ContentUnit::Sentence { text, runs }] = units.as_slice() else {
            panic!("inline tutor prose must be one sentence unit");
        };
        assert_eq!("Call `drop(value)` explicitly.", text);
        assert!(
            runs.iter().any(|run| run.code && run.text == "drop(value)"),
            "the backtick body must stay a code run: {runs:?}"
        );
    }

    #[test]
    fn tutor_answer_prose_splits_like_other_topic_prose() {
        assert_eq!(
            vec![sentence("First idea."), sentence("Second idea.")],
            tutor_answer_units("First idea. Second idea.")
        );
    }

    #[test]
    fn exam_text_keeps_prose_whole_with_code_runs_and_fences_its_program() {
        let units = exam_text_units(
            "Does this compile? Name the line that fails.\n\n```rust\nlet x = 5;\nx += 1;\n```\n\nExplain what `mut` changes.",
        );
        let [
            ContentUnit::Sentence { text: ask, .. },
            ContentUnit::Code { lines },
            ContentUnit::Sentence { runs, .. },
        ] = units.as_slice()
        else {
            panic!("question, program, follow-up expected: {units:?}");
        };
        assert_eq!("Does this compile? Name the line that fails.", ask);
        assert_eq!(
            &vec!["let x = 5;".to_string(), "x += 1;".to_string()],
            lines
        );
        assert!(
            runs.iter().any(|run| run.code && run.text == "mut"),
            "the backtick body must stay a code run: {runs:?}"
        );
    }

    #[test]
    fn an_unclosed_tutor_answer_fence_is_one_code_unit() {
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec!["let answer = 42;".into()]
            }],
            tutor_answer_units("```rust\nlet answer = 42;")
        );
    }

    #[test]
    fn a_lone_pipe_row_in_a_tutor_answer_stays_prose() {
        assert_eq!(vec![sentence("| value |")], tutor_answer_units("| value |"));
    }

    #[test]
    fn a_math_fence_renders_in_topic_and_blank_front_walks() {
        let lines: Vec<String> = ["```math", "x^2", "```"]
            .iter()
            .map(|line| line.to_string())
            .collect();
        let topic = topic_units(&lines);
        let front = blank_front_units(&lines, Vec::new(), Vec::new());
        for (surface, units) in [("topic", topic), ("front", front)] {
            let [ContentUnit::Sentence { text, runs }] = units.as_slice() else {
                panic!("a math fence in {surface} must be display math: {units:?}");
            };
            assert_eq!(text, "x^2");
            assert!(
                runs[0].math.as_ref().is_some_and(|math| math.display),
                "{surface} must carry a display math run: {runs:?}"
            );
        }
    }

    #[test]
    fn topic_and_blank_front_walks_share_the_bare_display_math_boundary() {
        let cases = [
            (
                "closed bare block",
                vec!["$$", "x^2 + y^2", "$$"],
                "x^2 + y^2",
            ),
            (
                "math fence control",
                vec!["```math", "x^2 + y^2", "```"],
                "x^2 + y^2",
            ),
        ];

        for (case, source, expected) in cases {
            let lines: Vec<String> = source.into_iter().map(str::to_string).collect();
            let surfaces = [
                ("topic", topic_units(&lines)),
                ("front", blank_front_units(&lines, Vec::new(), Vec::new())),
            ];
            for (surface, units) in surfaces {
                let [ContentUnit::Sentence { text, runs }] = units.as_slice() else {
                    panic!("{case} on {surface} must be display math: {units:?}");
                };
                assert_eq!(expected, text, "{case} on {surface}");
                assert!(
                    runs[0].math.as_ref().is_some_and(|math| math.display),
                    "{case} on {surface} must carry a display run: {runs:?}"
                );
            }
        }
        let unclosed: Vec<String> = ["$$", "x^2 + y^2"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(
            topic_units(&unclosed).is_empty(),
            "an unclosed bare opener stays in the topic's raw prose walk"
        );
    }

    #[test]
    fn a_front_fence_shaped_line_with_info_stays_inside() {
        let lines: Vec<String> = ["````", "````rust", "x", "````"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let units = blank_front_units(&lines, Vec::new(), Vec::new());
        assert_eq!(
            vec![ContentUnit::Code {
                lines: vec!["````rust".into(), "x".into()]
            }],
            units,
            "an info-carrying line is content, not a closer"
        );
    }

    #[test]
    fn a_nested_front_fence_is_one_code_unit_to_its_matching_closer() {
        let lines: Vec<String> = ["````", "a", "```", "b", "````"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let units = blank_front_units(&lines, Vec::new(), Vec::new());
        assert_eq!(
            units,
            vec![ContentUnit::Code {
                lines: vec!["a".into(), "```".into(), "b".into()]
            }]
        );
    }

    fn blank_front_units(
        lines: &[String],
        diagrams: Vec<crate::card::ResolvedDiagram>,
        fences: Vec<crate::card::AnswerFence>,
    ) -> Vec<ContentUnit> {
        let mut card = Card::plain(
            std::sync::Arc::from("deck.md"),
            format!("q\n{}", lines.join("\n")),
            vec!["answer".to_string()],
            Vec::new(),
            1,
        );
        card.region = Some(crate::card::RegionSlot::Single {
            stamp: Some(Arc::from("a1b2c3")),
            hidden: Some("answer".to_string()),
            line: 2,
            name: None,
        });
        card.resolved_diagrams = diagrams;
        card.answer_fences = fences;
        let mut projector = DisplayProjector::default();
        front_units_with(&card, &mut projector)
            .unwrap_or_default()
            .into_iter()
            .filter(|unit| {
                !matches!(unit, ContentUnit::Sentence { runs, .. }
                    if runs.iter().all(|run| run.math.as_ref().is_none_or(|math| !math.display)))
            })
            .collect()
    }

    #[test]
    fn a_card_without_a_blank_projects_its_front_like_plain_front_text() {
        let card = Card::plain(
            Arc::from("deck.md"),
            "Capital\nof France\n```\nx\n```".to_string(),
            vec!["Paris".to_string()],
            Vec::new(),
            1,
        );
        let mut projector = DisplayProjector::default();
        assert_eq!(
            front_units(&card.front),
            front_units_with(&card, &mut projector),
            "only a blank card splits its heading off as its own sentence"
        );
    }

    fn resolved(source: &str) -> Vec<crate::card::ResolvedDiagram> {
        vec![crate::card::ResolvedDiagram {
            fingerprint: crate::diagram::fingerprint(source),
            png: std::path::PathBuf::from("/ws/assets/deck-x/asset-aa.png"),
            geometry: crate::diagram::DiagramGeometry {
                image: "asset-aa.png".to_string(),
                image_width: 376,
                image_height: 228,
                logical_width: 188,
                logical_height: 114,
                labels: Vec::new(),
            },
        }]
    }

    fn record(source: &str) -> crate::card::AnswerFence {
        crate::card::AnswerFence {
            fingerprint: crate::diagram::fingerprint(source),
            interior: std::sync::Arc::from(source),
            spans: Vec::new(),
        }
    }

    #[test]
    fn a_clean_recorded_front_fence_resolves_through_its_record() {
        let source = "flowchart LR\n A-->B";
        let context: Vec<String> = [
            "prose line",
            "```rust",
            "let x = 1;",
            "```",
            "```mermaid",
            "flowchart LR",
            " A-->B",
            "```",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let fences = vec![record(source)];
        let units = blank_front_units(&context, resolved(source), fences);
        assert_eq!(2, units.len(), "{units:?}");
        assert!(
            matches!(&units[0], ContentUnit::Code { lines } if lines == &["let x = 1;"]),
            "a non-mermaid fence is code and consumes no record: {units:?}"
        );
        let ContentUnit::Diagram { alt, .. } = &units[1] else {
            panic!("the mermaid fence resolves through its record: {units:?}");
        };
        assert_eq!(source, alt, "the clean interior is the accessible text");
    }

    #[test]
    fn a_record_with_spans_or_no_resolution_stays_code_in_a_blank_front() {
        let source = "flowchart LR\n A-->B";
        let context: Vec<String> = ["```mermaid", "flowchart LR", " A-->B", "```"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let with_spans = crate::card::AnswerFence {
            spans: vec![crate::card::AnswerFenceSpan {
                line: 6,
                start: 0,
                end: 4,
            }],
            ..record(source)
        };
        let cases: [(Vec<crate::card::AnswerFence>, &str); 3] = [
            (vec![with_spans], "bound spans hold for span binding"),
            (vec![record("flowchart LR\n X-->Y")], "no resolution"),
            (Vec::new(), "no record at all"),
        ];
        for (fences, why) in cases {
            let units = blank_front_units(&context, resolved(source), fences);
            assert!(
                matches!(&units[0], ContentUnit::Code { .. }),
                "{why}: {units:?}"
            );
        }
    }

    #[test]
    fn a_masked_front_interior_resolves_by_record_never_by_its_own_text() {
        let authored = "flowchart LR\n![](x.png)\n A-->B";
        let context: Vec<String> = ["```mermaid", "flowchart LR", " A-->B", "```"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let fences = vec![record(authored)];
        let units = blank_front_units(&context, resolved(authored), fences);
        let ContentUnit::Diagram { alt, .. } = &units[0] else {
            panic!(
                "the record carries the unmasked fingerprint even where the \
                 displayed interior diverges: {units:?}"
            );
        };
        assert_eq!(
            authored, alt,
            "the accessible text is the authored interior, not the displayed one"
        );
    }

    /// Clients consume one fence-shaped unit per closed raw fence, so an
    /// empty fence must still emit its code unit: skipping it hands this
    /// fence the NEXT fence's unit and a later diagram lands one slot early.
    #[test]
    fn an_empty_fence_keeps_its_unit_slot_so_a_later_diagram_stays_aligned() {
        let source = "flowchart LR\n A-->B";
        let text = "```\n```\n```mermaid\nflowchart LR\n A-->B\n```";
        let mut projector = DisplayProjector::default();
        let units = text_units_with(
            text,
            &mut projector,
            false,
            &mut plain_fences(&resolved(source)),
        );
        assert_eq!(2, units.len(), "{units:?}");
        assert!(
            matches!(&units[0], ContentUnit::Code { lines } if lines.is_empty()),
            "the empty fence holds its slot: {units:?}"
        );
        assert!(
            matches!(&units[1], ContentUnit::Diagram { .. }),
            "{units:?}"
        );
    }

    /// The server resolves availability: no resolved stamp, a stale
    /// fingerprint, or a non-mermaid fence all stay code units in place.
    #[test]
    fn unresolved_stale_and_foreign_fences_stay_code_units() {
        let mut projector = DisplayProjector::default();
        let cases: [(&str, Vec<crate::card::ResolvedDiagram>, &str); 3] = [
            (
                "```mermaid\nflowchart LR\n A-->B\n```",
                Vec::new(),
                "unfrozen",
            ),
            (
                "```mermaid\nflowchart LR\n A-->B\n```",
                resolved("flowchart LR\n A-->EDITED"),
                "stale fingerprint",
            ),
            (
                "```rust\nflowchart LR\n A-->B\n```",
                resolved("flowchart LR\n A-->B"),
                "non-mermaid fence",
            ),
        ];
        for (text, diagrams, why) in cases {
            let units = text_units_with(text, &mut projector, false, &mut plain_fences(&diagrams));
            assert!(
                matches!(&units[0], ContentUnit::Code { .. }),
                "{why}: must stay a code unit, got {units:?}"
            );
        }
    }
}
