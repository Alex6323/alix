use serde::{Deserialize, Serialize};

use crate::{
    answer::{self, Input, Mode},
    augment::AugmentCache,
    card::{AnswerSpace, Card},
    choice::{self, ChoiceQuestion},
    depth::{self, Depth},
    inline::{DisplayProjector, InlineRun},
    render::{self, ContentUnit},
    session::{self, Session},
    store::Store,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RegionRole {
    /// A region THIS card asks: masked until answered, then revealed.
    Asked,
    /// Another card's blank on the same media: masked, never revealed here.
    Mask,
    /// A cover: masked while its content could give an answer away; whether
    /// it reveals on answer travels in `reveal_on_answer`, never in the role.
    Cover,
}

/// One drawable region (ADR 0034). Geometry is JSON numbers in the unit the
/// author wrote.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RegionView {
    pub role: RegionRole,
    /// Whether local answer reveal unmasks this region: an asked blank and a
    /// plain card's cover do, a sibling mask and a region card's cover never
    /// do. Carried per region because the role alone cannot say (ADR 0034,
    /// cover reveal split).
    pub reveal_on_answer: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// `"px"` or `"%"`, one per region by the per-media unit law.
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CropView {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub unit: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ImageView {
    pub src: String,
    pub alt: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<RegionView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CropView>,
}

/// One note as a client renders it: its badge and the display units of its
/// body.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct NoteView {
    pub badge: crate::card::Badge,
    pub units: Vec<ContentUnit>,
}

/// A blank card's question with its own blanks filled in up to this step.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct FrontStep {
    pub front: String,
    #[serde(default)]
    pub front_runs: Vec<InlineRun>,
    #[serde(default)]
    pub front_units: Option<Vec<ContentUnit>>,
    #[serde(default)]
    pub rects_revealed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CardView {
    pub front: String,
    #[serde(default)]
    pub front_runs: Vec<InlineRun>,
    #[serde(default)]
    pub front_units: Option<Vec<ContentUnit>>,
    /// One per own blank in directive order, the last one fully revealed;
    /// empty on a plain card.
    #[serde(default)]
    pub front_steps: Vec<FrontStep>,
    /// For each asked `⍰` in `front_runs`, in reading order, the index of the
    /// answer step it asks. Empty unless every asked blank is a text span
    /// outside math and fences.
    #[serde(default)]
    pub hole_steps: Vec<usize>,
    /// The card's topic: its `# ` heading and that topic's prose, shown
    /// only on demand. Image syntax inside it stays prose.
    #[serde(default)]
    pub topic_context: Vec<String>,
    #[serde(default)]
    pub topic_context_runs: Vec<Vec<InlineRun>>,
    /// Fence-shaped units only, in fence order.
    #[serde(default)]
    pub topic_context_units: Vec<ContentUnit>,
    pub back: Vec<String>,
    #[serde(default)]
    pub back_runs: Vec<Vec<InlineRun>>,
    #[serde(default)]
    pub back_units: Vec<ContentUnit>,
    /// The steps a client walks the answer in: one per gradeable line, one
    /// per quotation run. Reveal counts every step; typing counts only the
    /// gradeable ones.
    #[serde(default)]
    pub answer_steps: Vec<crate::render::AnswerStep>,
    pub reshaped: bool,
    pub note: Vec<NoteView>,
    #[serde(default)]
    pub hints: Vec<Vec<ContentUnit>>,
    pub images: Vec<ImageView>,
    pub images_back: Vec<ImageView>,
    pub citations: Vec<CitationView>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CitationView {
    pub locator: String,
    pub excerpt: Option<ExcerptView>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExcerptView {
    pub path: String,
    pub lines: Vec<ExcerptLine>,
    pub truncated: bool,
    pub prose: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ExcerptLine {
    pub n: usize,
    pub text: String,
}

/// Without roots every citation keeps its locator and resolves nothing.
pub fn resolve_citations(
    card: &Card,
    roots: Option<&crate::cite::CitationRoots>,
) -> Vec<CitationView> {
    card.citations
        .iter()
        .map(|citation| {
            let mut view = CitationView {
                locator: citation.locator.to_string(),
                excerpt: None,
                error: None,
            };
            if let Some(roots) = roots {
                match roots.checked_excerpt(citation) {
                    Ok(excerpt) => view.excerpt = Some(excerpt_view(&excerpt.capped_for_display())),
                    Err(error) => view.error = Some(format!("{error:#}")),
                }
            }
            view
        })
        .collect()
}

pub fn excerpt_view(excerpt: &crate::source::Excerpt) -> ExcerptView {
    ExcerptView {
        path: excerpt.path.display().to_string(),
        lines: excerpt
            .lines
            .iter()
            .map(|(n, text)| ExcerptLine {
                n: *n,
                text: text.clone(),
            })
            .collect(),
        truncated: excerpt.truncated,
        prose: excerpt.is_prose(),
    }
}

fn image_views(
    images: &[crate::card::CardImage],
    asked: &dyn Fn(Option<&str>) -> bool,
    covers_reveal: bool,
) -> Vec<ImageView> {
    use crate::parser::region::{RegionGeometry, RegionKind};
    let unit = |percent: bool| if percent { "%" } else { "px" }.to_string();
    images
        .iter()
        .map(|image| ImageView {
            src: image.src.display().to_string(),
            alt: image.alt.clone(),
            regions: image
                .regions
                .iter()
                .filter_map(|region| {
                    let RegionGeometry::Rect {
                        x,
                        y,
                        width,
                        height,
                    } = &region.geometry
                    else {
                        return None;
                    };
                    let role = match region.kind {
                        RegionKind::Cover => RegionRole::Cover,
                        RegionKind::Blank if asked(region.stamp.as_deref()) => RegionRole::Asked,
                        RegionKind::Blank => RegionRole::Mask,
                    };
                    let reveal_on_answer = match role {
                        RegionRole::Asked => true,
                        RegionRole::Mask => false,
                        RegionRole::Cover => covers_reveal,
                    };
                    Some(RegionView {
                        role,
                        reveal_on_answer,
                        x: x.value,
                        y: y.value,
                        width: width.value,
                        height: height.value,
                        unit: unit(x.percent),
                    })
                })
                .collect(),
            crop: image.crop.as_ref().map(|crop| CropView {
                x: crop.x.value,
                y: crop.y.value,
                width: crop.width.value,
                height: crop.height.value,
                unit: unit(crop.x.percent),
            }),
        })
        .collect()
}

/// A cover reveals with the answer only on a card whose block poses no
/// sibling questions the cover could give away: neither a region card nor a
/// cloze sub-card.
pub(crate) fn covers_reveal(card: &Card) -> bool {
    !card.is_blank_card()
}

/// Which stamps the projected card asks: a single region's own stamp, a
/// group's member stamps, and none for an ordinary card.
fn asked_stamps(card: &Card) -> Vec<std::sync::Arc<str>> {
    match &card.region {
        None => Vec::new(),
        Some(crate::card::RegionSlot::Single { stamp, .. }) => stamp.iter().cloned().collect(),
        Some(crate::card::RegionSlot::Group { members, .. }) => {
            members.iter().filter_map(|m| m.stamp.clone()).collect()
        }
    }
}

impl From<&Card> for CardView {
    fn from(card: &Card) -> Self {
        let mut projector = DisplayProjector::default();
        CardView::project(card, &mut projector)
    }
}

impl CardView {
    pub fn project(card: &Card, projector: &mut DisplayProjector) -> Self {
        Self::project_in(card, projector, AnswerSpace::Displayed)
    }

    /// One card, served in ONE answer space. Every answer-bearing field moves
    /// together: a typed check grades what it serves, so serving a reshape it
    /// does not grade is what let an unvalidated model relabel become the
    /// exact target (Codex, 2026-08-25).
    pub fn project_in(card: &Card, projector: &mut DisplayProjector, space: AnswerSpace) -> Self {
        projector.set_definitions(card.definitions.clone());
        projector.set_holes(card.is_blank_card());
        let (front, front_runs) = project_block(&card.front, projector);
        let front_units = render::front_units_with(card, projector);
        let front_steps = card
            .front_steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let (front, front_runs) = project_block(step, projector);
                FrontStep {
                    front,
                    front_runs,
                    front_units: render::front_text_units(card, step, projector),
                    rects_revealed: card.rect_step.is_some_and(|rect| index >= rect),
                }
            })
            .collect();
        projector.set_holes(false);
        let lines = card.answer_lines(space);
        let (back, back_runs) = project_lines(lines, projector);
        let back_units = render::answer_units_with(lines, projector, &card.resolved_diagrams);
        let answer_steps = render::card_answer_steps(card, projector, space);
        let topic_context_runs = card
            .topic_context
            .iter()
            .map(|line| projector.project(line))
            .collect();
        CardView {
            front,
            front_runs,
            front_units,
            front_steps,
            hole_steps: card.hole_steps.clone(),
            topic_context: card.topic_context.clone(),
            topic_context_runs,
            topic_context_units: render::topic_units(&card.topic_context),
            back,
            back_runs,
            back_units,
            answer_steps,
            reshaped: space == AnswerSpace::Displayed && card.display_back.is_some(),
            note: render::note_views_with(card, projector),
            hints: render::hint_units_with(card, projector),
            images: {
                let stamps = asked_stamps(card);
                let asked = move |stamp: Option<&str>| {
                    stamp.is_some_and(|s| stamps.iter().any(|a| a.as_ref() == s))
                };
                image_views(&card.images, &asked, covers_reveal(card))
            },
            images_back: {
                let stamps = asked_stamps(card);
                let asked = move |stamp: Option<&str>| {
                    stamp.is_some_and(|s| stamps.iter().any(|a| a.as_ref() == s))
                };
                image_views(&card.images_back, &asked, covers_reveal(card))
            },
            citations: resolve_citations(card, None),
        }
    }
}

fn project_block(text: &str, projector: &mut DisplayProjector) -> (String, Vec<InlineRun>) {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let (content_lines, line_runs) = project_lines(&lines, projector);
    let mut runs = Vec::new();
    for (index, mut projected) in line_runs.into_iter().enumerate() {
        if index > 0 {
            runs.push(InlineRun {
                text: "\n".to_string(),
                ..InlineRun::default()
            });
        }
        runs.append(&mut projected);
    }
    (content_lines.join("\n"), runs)
}

fn project_lines(
    lines: &[String],
    projector: &mut DisplayProjector,
) -> (Vec<String>, Vec<Vec<InlineRun>>) {
    let mut content = Vec::with_capacity(lines.len());
    let mut display = Vec::with_capacity(lines.len());
    let mut code_fence: Option<(char, usize)> = None;
    for line in lines {
        let marker = fence_marker(line);
        let fence = match code_fence {
            None => marker.is_some(),
            Some((open, len)) => crate::parser::closes_fence(line.trim_start(), open, len),
        };
        let runs = if code_fence.is_some() || fence {
            literal_runs(line)
        } else {
            projector.project(line)
        };
        content.push(runs.iter().map(|run| run.text.as_str()).collect());
        display.push(runs);
        if fence {
            code_fence = if code_fence.is_some() { None } else { marker };
        }
    }
    (content, display)
}

fn fence_marker(line: &str) -> Option<(char, usize)> {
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

fn literal_runs(text: &str) -> Vec<InlineRun> {
    if text.is_empty() {
        Vec::new()
    } else {
        let mut text = text.to_string();
        crate::inline::strip_answer_marker(&mut text);
        vec![InlineRun {
            text,
            ..InlineRun::default()
        }]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ReviewState {
    pub card: Option<CardView>,
    pub mode: Mode,
    pub depth: Depth,
    pub introducing: bool,
    pub topic_first: bool,
    /// The correct index is deliberately absent here: it only travels in
    /// [`ChoiceFeedback`], so this payload can never leak the answer.
    pub choices: Option<Vec<String>>,
    /// `Some(true)` when the served pick is select-all-that-apply
    /// (`choices: multiple`); absent on a single pick and off `choice` mode.
    #[serde(default)]
    pub choices_multiple: Option<bool>,
    #[serde(default)]
    pub choice_runs: Option<Vec<Vec<InlineRun>>>,
    pub keypoints: Option<Vec<String>>,
    #[serde(default)]
    pub keypoint_runs: Option<Vec<Vec<InlineRun>>>,
    pub input: Input,
    pub finished: bool,
    pub remaining: u32,
    pub initial: u32,
    pub reviews: u32,
    pub passed: u32,
    pub failed: u32,
    // Distinguishes an introduction-only sitting: without it, a first pass over a
    // fresh deck reads as "reviewed 0".
    pub introduced: u32,
    pub partial: u32,
    pub can_restart: bool,
    pub next_due_ms: Option<u64>,
    // The uncapped backlog beyond this sitting, populated only at done: how many
    // due (or met-but-unrecognized) and never-met cards a chained sitting would
    // still find.
    pub due_left: u32,
    pub new_left: u32,
    // Deck-wide lifetime standing, populated only at done: how many of the
    // deck's cards have ever been met, out of how many it holds.
    pub met_total: u32,
    pub deck_total: u32,
    /// Present only on an exhausted Recognize done: what the depth filter hid,
    /// so the summary can point at Recall or at augmenting instead of at
    /// nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recognize_gap: Option<session::RecognizeGap>,
    /// A failed progress save, kept until one succeeds; review continues in
    /// memory (non-fatal, mirroring the serve loop's banner semantics). The
    /// builder leaves it `None`; a stateful caller stamps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_error: Option<String>,
    /// Deck-load diagnostics (a stamped diagram that did not resolve). The
    /// builder leaves it empty; a stateful caller stamps it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub load_warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChoiceFeedback {
    pub chosen: usize,
    pub correct: usize,
    pub passed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MultiChoiceFeedback {
    pub chosen: Vec<usize>,
    pub correct: Vec<usize>,
    pub passed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CheckFeedback {
    pub results: Vec<answer::TypedResult>,
    pub passed: bool,
}

pub fn state(
    session: &Session,
    store: &Store,
    augment: &AugmentCache,
    citation_roots: &std::collections::HashMap<String, crate::cite::CitationRoots>,
    now_ms: Option<u64>,
) -> ReviewState {
    let now = now_ms.unwrap_or_else(session::now_ms);
    let card = session.current();
    let depth = session.depth();
    let base_mode = card
        .map(|c| depth::check_for(c.reveal.unwrap_or_default(), depth, c))
        .unwrap_or_default();
    let introducing = session.introducing(store);
    let question = current_question(session, store, augment);
    let choices_multiple = question
        .as_ref()
        .is_some_and(|q| q.multiple)
        .then_some(true);
    let choices = question.map(|q| q.options);
    // Falls back to Flip when no pick can be built (no distractors): claiming
    // a choice with nothing to choose would strand the card.
    let mode = if base_mode == Mode::Choice && choices.is_none() {
        Mode::Flip
    } else {
        base_mode
    };
    // Falls back to the card's AUTHORED claims, never the reshaped
    // display_back and never a supporting quotation, so the checklist rubric
    // stays truthful.
    let keypoints = if !introducing && mode == Mode::Explain {
        card.map(|c| {
            c.id()
                .and_then(|id| {
                    augment
                        .keypoints(&id, c.content_fingerprint)
                        .map(<[String]>::to_vec)
                })
                .unwrap_or_else(|| crate::render::gradeable_answer_lines(c, AnswerSpace::Authored))
        })
    } else {
        None
    };
    let mut projector = DisplayProjector::default();
    let space = if mode.is_typed() {
        AnswerSpace::Authored
    } else {
        AnswerSpace::Displayed
    };
    let card_view = card.map(|card| CardView {
        citations: resolve_citations(card, citation_roots.get(&*card.deck_id)),
        ..CardView::project_in(card, &mut projector, space)
    });
    let choice_runs = choices.as_ref().map(|choices| {
        choices
            .iter()
            .map(|choice| projector.project(choice))
            .collect()
    });
    let keypoint_runs = keypoints.as_ref().map(|keypoints| {
        keypoints
            .iter()
            .map(|keypoint| projector.project(keypoint))
            .collect()
    });
    let finished = session.is_finished();
    // Only the done screen reads the backlog split, and it re-scans every card,
    // so keep it off the live path.
    let (due_left, new_left) = if finished {
        session.remaining_split(store, now)
    } else {
        (0, 0)
    };
    let (met_total, deck_total) = if finished {
        session.deck_progress(store)
    } else {
        (0, 0)
    };
    ReviewState {
        card: card_view,
        mode,
        depth,
        introducing,
        topic_first: session.topic_first_for_current(),
        choices,
        choices_multiple,
        choice_runs,
        keypoints,
        keypoint_runs,
        // Last in the chain, after the card's own directive and the deck's:
        // the rule fills a gap and never overrules what an author wrote.
        input: card.and_then(|c| c.input).unwrap_or_default(),
        finished,
        remaining: session.remaining() as u32,
        initial: session.initial_size as u32,
        reviews: session.stats.reviews as u32,
        passed: session.stats.passed as u32,
        failed: session.stats.failed as u32,
        introduced: session.stats.introduced as u32,
        partial: session.stats.partial as u32,
        can_restart: session.has_due_now(store, now),
        // Both scopes, since a card met in an earlier sitting is not in this
        // roster and can open well before anything this sitting cooled.
        next_due_ms: finished
            .then(|| {
                [
                    session.next_servable_at(store, now),
                    session.next_due_at(store),
                ]
                .into_iter()
                .flatten()
                .filter(|&t| t > now)
                .min()
            })
            .flatten(),
        due_left: due_left as u32,
        new_left: new_left as u32,
        met_total: met_total as u32,
        deck_total: deck_total as u32,
        recognize_gap: finished
            .then(|| session.recognize_gap(store, now))
            .flatten(),
        save_error: None,
        load_warnings: Vec::new(),
    }
}

// The single place a question is built: `state`'s options and `choose`'s
// correct index must both come from here, or they drift out of lockstep.
pub fn current_question(
    session: &Session,
    store: &Store,
    augment: &AugmentCache,
) -> Option<ChoiceQuestion> {
    let card = session.current()?;
    let id = card.id()?;
    let seed = choice::seed_for(&id, session.choice_seed(), session.appearance(&id));
    if card.multiple_choice {
        // Select-all builds only from the authored option set: AI and sampled
        // distractor pools are shaped for one correct answer.
        let introducing = session.introducing(store);
        if session.depth() != Depth::Recognize && !introducing {
            return None;
        }
        return authored_question(card, seed);
    }
    if session.depth() == Depth::Recognize {
        if !card.authored_distractors.is_empty() {
            return authored_question(card, seed);
        }
        if let Some(ai) = augment.distractors(&id, card.content_fingerprint)
            && let Some(question) = choice::build(card, seed, ai)
        {
            return Some(question);
        }
        return choice::build_sampled(card, seed, session.cards());
    }
    // `introducing`, not a bare store check: a card revealed this sitting
    // is already engaged in the store but keeps its introduction question.
    if session.introducing(store) {
        if !card.authored_distractors.is_empty() {
            return authored_question(card, seed);
        }
        let ai = augment.distractors(&id, card.content_fingerprint);
        return choice::recognition_question(card, seed, ai);
    }
    None
}

pub fn authored_question(card: &Card, seed: u64) -> Option<ChoiceQuestion> {
    if card.multiple_choice {
        return choice::build_authored_multi(card, seed, &card.authored_distractors);
    }
    choice::build_authored(card, seed, &card.authored_distractors)
}

pub fn choose(
    session: &Session,
    store: &Store,
    augment: &AugmentCache,
    chosen: usize,
) -> Option<ChoiceFeedback> {
    choice_feedback(&current_question(session, store, augment)?, chosen)
}

pub fn choose_multi(
    session: &Session,
    store: &Store,
    augment: &AugmentCache,
    chosen: &[usize],
) -> Option<MultiChoiceFeedback> {
    multi_choice_feedback(&current_question(session, store, augment)?, chosen)
}

pub fn choice_feedback(question: &ChoiceQuestion, chosen: usize) -> Option<ChoiceFeedback> {
    if question.multiple {
        return None;
    }
    Some(ChoiceFeedback {
        chosen,
        correct: question.correct,
        passed: chosen == question.correct,
    })
}

pub fn multi_choice_feedback(
    question: &ChoiceQuestion,
    chosen: &[usize],
) -> Option<MultiChoiceFeedback> {
    if !question.multiple {
        return None;
    }
    let mut set: Vec<usize> = chosen.to_vec();
    set.sort_unstable();
    set.dedup();
    if set.iter().any(|&index| index >= question.options.len()) {
        return None;
    }
    Some(MultiChoiceFeedback {
        passed: set == question.correct_set,
        chosen: set,
        correct: question.correct_set.clone(),
    })
}

pub fn check_typed(session: &Session, lines: &[String]) -> Option<CheckFeedback> {
    let card = session.current()?;
    let mode = depth::check_for(card.reveal.unwrap_or_default(), session.depth(), card);
    // A quotation is supporting content, not the answer's own prose: typing it
    // back tests transcription rather than understanding.
    let expected: Vec<String> = crate::render::gradeable_answer_lines(card, AnswerSpace::Authored)
        .iter()
        .map(|line| crate::inline::strip_inline_with(line, &card.definitions))
        .collect();
    if expected.is_empty() {
        return Some(CheckFeedback {
            results: Vec::new(),
            passed: false,
        });
    }
    let (results, passed) = if mode == Mode::TypeLine {
        // One field at a time: the reply covers the prefix the learner has
        // actually submitted, so the client can tell progress from completion.
        let attempted = lines.len().min(expected.len());
        let results = answer::grade_lines_ordered(lines, &expected[..attempted]);
        let complete = lines.len() == expected.len();
        let passed = complete && results.iter().all(|r| r.passed);
        (results, passed)
    } else if !card.hole_steps.is_empty() {
        let results = answer::grade_lines_ordered(lines, &expected);
        let passed = results.iter().all(|r| r.passed);
        (results, passed)
    } else {
        let results = answer::grade_lines_unordered(lines, &expected);
        let passed = results.iter().all(|r| r.passed);
        (results, passed)
    };
    Some(CheckFeedback { results, passed })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_hint_renders_as_its_own_unit_list_in_authored_order() {
        let deck = parser::parse(
            "d.md",
            "## Q\n> [!TIP]\n> first **hint**\n\n> [!TIP]\n> second\n\n---\nanswer\n",
        )
        .unwrap();
        let view = CardView::from(&deck.cards[0]);
        let texts: Vec<Vec<String>> = view
            .hints
            .iter()
            .map(|units| {
                units
                    .iter()
                    .map(|unit| match unit {
                        ContentUnit::Sentence { text, .. } => text.clone(),
                        other => format!("{other:?}"),
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            vec![
                vec!["first **hint**".to_string()],
                vec!["second".to_string()]
            ],
            texts
        );
        assert!(
            view.back.iter().all(|line| !line.contains("hint")),
            "no hint text in the answer: {:?}",
            view.back
        );
    }

    #[test]
    fn a_reference_link_resolves_against_its_own_decks_definitions() {
        let deck = parser::parse(
            "d.md",
            "## Q\nsee [the ref][r] here\n[r]: https://alix.study\n",
        )
        .unwrap();
        let view = CardView::from(&deck.cards[0]);
        assert!(
            view.back_runs[0]
                .iter()
                .any(|run| run.link && run.text == "the ref"),
            "the card's own table styles its reference: {:?}",
            view.back_runs
        );
        let stray = parser::parse("other.md", "## Q\nsee [the ref][r] here\nanswer\n").unwrap();
        let stray_view = CardView::from(&stray.cards[0]);
        assert!(
            stray_view.back_runs[0].iter().all(|run| !run.link),
            "a deck without the definition keeps the form prose: {:?}",
            stray_view.back_runs
        );
    }
    use crate::{
        answer::Mode,
        augment::AugmentCache,
        card::Card,
        depth::Depth,
        parser,
        scheduler::{Fsrs, Grade},
        session::{Session, SessionOptions},
        store::Store,
    };

    // NOW must stay past T0 + the introduction cooldown, or seen cards won't be
    // servable.
    const T0: u64 = 1_000_000;
    const NOW: u64 = T0 + crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS + 1_000;

    // Stamps each card with a distinct token (cloze sub-cards share their
    // card's token) so store/augment lookups below key on real ids.
    fn parse(text: &str) -> Vec<Card> {
        let mut cards = parser::parse_str("deck.md", text).unwrap();
        let mut n = 0;
        let mut last_line = 0;
        for card in &mut cards {
            if card.line != last_line {
                n += 1;
                last_line = card.line;
            }
            card.token = Some(std::sync::Arc::from(format!("tok{n}").as_str()));
        }
        cards
    }

    fn fixtures() -> (Store, AugmentCache, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().join("p.json")).unwrap();
        let augment = AugmentCache::open(dir.path().join("a.json"));
        (store, augment, dir)
    }

    #[test]
    fn multiline_projection_keeps_line_breaks_in_text_and_runs() {
        let mut projector = DisplayProjector::default();
        let (text, runs) = project_block("first\nsecond", &mut projector);
        assert_eq!("first\nsecond", text);
        assert_eq!(
            "first\nsecond",
            runs.iter().map(|run| run.text.as_str()).collect::<String>()
        );
    }

    #[test]
    fn only_the_matching_marker_closes_a_projected_code_fence() {
        let lines = ["```", "$x$", "~~~", "$y$", "```", "$z$"]
            .map(str::to_string)
            .to_vec();
        let mut projector = DisplayProjector::default();
        let (_, runs) = project_lines(&lines, &mut projector);
        assert!(runs[..5].iter().flatten().all(|run| run.math.is_none()));
        assert!(runs[5].iter().any(|run| run.math.is_some()));
    }

    #[test]
    fn a_shorter_marker_does_not_close_a_longer_projected_fence() {
        let lines = ["````", "$x$", "```", "$y$", "````", "$z$"]
            .map(str::to_string)
            .to_vec();
        let mut projector = DisplayProjector::default();
        let (_, runs) = project_lines(&lines, &mut projector);
        assert!(runs[..5].iter().flatten().all(|run| run.math.is_none()));
        assert!(runs[5].iter().any(|run| run.math.is_some()));
    }

    /// Spec law 14, the projection half: a topic arrives as raw lines plus
    /// inline runs, its fences collapse into one code unit each, and image
    /// syntax inside it stays prose rather than becoming a media element.
    #[test]
    fn a_topic_projects_as_prose_runs_and_code_fences_never_as_media() {
        let text = "# *Ownership* and $x$\n\nProse before the card.\n\n```rust\nlet x = 1;\n```\n\n![](assets/diagram.png)\n\n## q\na\n";
        let cards = crate::parser::parse_str("t", text).expect("the fixture parses");
        let card = &cards[0];
        let view = CardView::from(card);

        assert_eq!(
            card.topic_context, view.topic_context,
            "the raw topic lines ride the view untouched"
        );
        assert!(
            view.topic_context
                .iter()
                .any(|line| line.contains("assets/diagram.png")),
            "the image line is carried as text: {:?}",
            view.topic_context
        );
        assert_eq!(
            view.topic_context.len(),
            view.topic_context_runs.len(),
            "every topic line gets its inline runs"
        );
        assert!(
            view.topic_context_runs
                .iter()
                .flatten()
                .any(|run| run.math.is_some()),
            "math in a topic heading projects like any other context line"
        );
        assert_eq!(
            1,
            view.topic_context_units.len(),
            "the rust fence is one unit: {:?}",
            view.topic_context_units
        );
        let ContentUnit::Code { lines } = &view.topic_context_units[0] else {
            panic!(
                "a topic fence is code, never a diagram: {:?}",
                view.topic_context_units
            );
        };
        assert_eq!(vec!["let x = 1;".to_string()], *lines);
        assert!(
            !view
                .topic_context_units
                .iter()
                .any(|unit| matches!(unit, ContentUnit::Diagram { .. })),
            "nothing freezes a topic fence, so it can never resolve to media"
        );
        assert!(
            view.images.is_empty() && view.images_back.is_empty(),
            "a topic image line adds no media element"
        );
    }

    fn session_at(cards: Vec<Card>, store: &mut Store, depth: Depth, now: u64) -> Session {
        Session::new(
            cards,
            store,
            Box::new(Fsrs::default()),
            SessionOptions {
                depth,
                ..Default::default()
            },
            now,
        )
    }

    fn seen(store: &mut Store, cards: &[Card]) {
        for card in cards {
            store
                .get_or_insert(&card.id().unwrap())
                .introduced_ms
                .get_or_insert(T0);
        }
    }

    fn arm(augment: &mut AugmentCache, cards: &[Card]) {
        for card in cards {
            augment.set_distractors(
                &card.id().unwrap(),
                vec!["w1".to_string(), "w2".to_string(), "w3".to_string()],
                card.content_fingerprint,
            );
        }
    }

    #[test]
    fn mode_follows_the_depth_and_reveal_matrix() {
        let (mut store, mut augment, _dir) = fixtures();
        let flip = parse("## q\na\n");
        let line = parse("## q\none\ntwo\n<!-- reveal: line -->\n");
        let many = parse(FOUR);
        seen(&mut store, &flip);
        seen(&mut store, &line);
        seen(&mut store, &many);
        arm(&mut augment, &many);

        let cases = [
            (flip.clone(), Depth::Recall, Mode::Flip),
            (line.clone(), Depth::Recall, Mode::LineByLine),
            (flip.clone(), Depth::Reconstruct, Mode::Typing),
            (line.clone(), Depth::Reconstruct, Mode::TypeLine),
            (many, Depth::Recognize, Mode::Choice),
        ];
        for (cards, depth, want) in cases {
            let session = session_at(cards, &mut store, depth, NOW);
            assert!(session.current().is_some(), "{depth:?} serves the card");
            assert_eq!(
                state(&session, &store, &augment, &Default::default(), Some(NOW)).mode,
                want,
                "{depth:?}"
            );
        }
    }

    #[test]
    fn the_next_opening_is_the_decks_earliest_not_this_sittings() {
        let cooldown = crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS;
        let (mut store, augment, _dir) = fixtures();
        let both = parse("## a\n1\n\n## b\n2\n");
        let earlier = both[0].id().unwrap();
        let later = both[1].id().unwrap();
        store.get_or_insert(&earlier).introduced_ms = Some(T0);

        // A sitting one minute on: the earlier card is still cooling, so only
        // the never-met one is rostered, and it cools a minute behind it.
        let now = T0 + 60_000;
        let mut session = session_at(both, &mut store, Depth::Recall, now);
        assert_eq!(
            Some(later),
            session.current().and_then(Card::id),
            "the cooling card stays out of this sitting"
        );
        session.introduce_current(&mut store, now);
        assert!(session.is_finished());

        assert_eq!(
            Some(T0 + cooldown),
            state(&session, &store, &augment, &Default::default(), Some(now)).next_due_ms,
            "the summary counts down to the earliest card in the deck"
        );
    }

    #[test]
    fn introducing_flags_a_first_encounter_only() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q\na\n");
        let fresh = session_at(cards.clone(), &mut store, Depth::Recall, NOW);
        assert!(
            state(&fresh, &store, &augment, &Default::default(), Some(NOW)).introducing,
            "never-seen card"
        );

        seen(&mut store, &cards);
        let again = session_at(cards, &mut store, Depth::Recall, NOW);
        assert!(
            !state(&again, &store, &augment, &Default::default(), Some(NOW)).introducing,
            "seen card"
        );
    }

    #[test]
    fn a_presented_but_unacknowledged_card_keeps_its_introduction_on_ramp() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q\na\n");
        let first = session_at(cards.clone(), &mut store, Depth::Recall, NOW);
        assert!(state(&first, &store, &augment, &Default::default(), Some(NOW)).introducing);
        drop(first);

        let again = session_at(cards, &mut store, Depth::Recall, NOW + 1);
        assert!(
            state(&again, &store, &augment, &Default::default(), Some(NOW + 1)).introducing,
            "presentation persists nothing, so the reopened card is still introducing"
        );
    }

    #[test]
    fn card_view_carries_context_note_and_images() {
        let (mut store, augment, _dir) = fixtures();
        let mut cards = parse(
            "## q\nthe answer is here\n<!-- blank: span hidden=\"answer\" b:a1b2c3 -->\n> [!NOTE]\n> a note line\n",
        );
        cards[0].images = vec![crate::card::CardImage {
            src: "/pics/front.png".into(),
            alt: None,
            regions: Vec::new(),
            crop: None,
        }];
        cards[0].images_back = vec![crate::card::CardImage {
            src: "/pics/back.png".into(),
            alt: None,
            regions: Vec::new(),
            crop: None,
        }];
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        let card = state(&session, &store, &augment, &Default::default(), Some(NOW))
            .card
            .expect("a card");
        assert!(
            card.front.contains("⍰"),
            "the cloze front blanks the hole: {:?}",
            card.front
        );
        assert_eq!(card.back, ["answer"], "the gap text is the answer");
        assert_eq!(
            card.note,
            [NoteView {
                badge: crate::card::Badge::Note,
                units: vec![ContentUnit::Sentence {
                    text: "a note line".into(),
                    runs: crate::inline::parse_inline("a note line"),
                }],
            }]
        );
        assert_eq!(
            card.images
                .iter()
                .map(|i| i.src.as_str())
                .collect::<Vec<_>>(),
            ["/pics/front.png"]
        );
        assert_eq!(
            card.images_back
                .iter()
                .map(|i| i.src.as_str())
                .collect::<Vec<_>>(),
            ["/pics/back.png"]
        );
    }

    fn blank_shapes() -> Vec<Card> {
        let text = concat!(
            "## The trust root is the genesis committee.\n",
            "<!-- blank: span hidden=\"genesis committee\" b:a1b2c3 -->\n",
            "\n",
            "## anatomy\n",
            "the lunate sits beside the hamate bone\n",
            "<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->\n",
            "<!-- blank: span hidden=\"hamate\" b:d4e5f6 -->\n",
            "<!-- cover: span hidden=\"bone\" -->\n",
            "\n",
            "## q\n",
            "alpha beta gamma\n",
            "<!-- blank: span [g] hidden=\"alpha\" b:a1b2c3 -->\n",
            "<!-- blank: span [g] hidden=\"gamma\" b:d4e5f6 -->\n",
            "\n",
            "## name the parts\n",
            "![a hand](hand.png)\n",
            "<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"lunate\" b:a1b2c3 -->\n",
            "\n",
            "## solve\n",
            "$x = 4ac + b^2$\n",
            "<!-- blank: span hidden=\"4ac\" b:a1b2c3 -->\n",
            "\n",
            "## the request path\n",
            "```mermaid\n",
            "flowchart LR\n",
            "  C[store] --> B[Cache]\n",
            "```\n",
            "<!-- blank: span hidden=\"store\" -->\n",
            "<!-- blank: span hidden=\"Cache\" -->\n",
        );
        let interior = "flowchart LR\n  C[store] --> B[Cache]";
        let label = |id: &str, text: &str, y: u32| {
            let start = interior.find(text).unwrap() as u32;
            crate::diagram::GeometryLabel {
                id: id.into(),
                text: text.into(),
                source: crate::diagram::LabelSource::Range {
                    start,
                    end: start + text.len() as u32,
                },
                bounds: crate::diagram::PixelBox {
                    x: 10,
                    y,
                    width: 100,
                    height: 40,
                },
            }
        };
        let resolved = crate::card::ResolvedDiagram {
            fingerprint: crate::diagram::fingerprint(interior),
            png: std::path::PathBuf::from("/ws/assets/deck-x/asset-aa.png"),
            geometry: crate::diagram::DiagramGeometry {
                image: "asset-aa.png".to_string(),
                image_width: 376,
                image_height: 228,
                logical_width: 188,
                logical_height: 114,
                labels: vec![label("C", "store", 10), label("B", "Cache", 50)],
            },
        };
        let mut cards = parse(text);
        for card in cards
            .iter_mut()
            .filter(|card| card.front.contains("request path"))
        {
            card.resolved_diagrams = vec![resolved.clone()];
        }
        cards
    }

    fn strings_under(value: &serde_json::Value, skip: &[&str], out: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => out.push(text.clone()),
            serde_json::Value::Array(items) => {
                for item in items {
                    strings_under(item, skip, out);
                }
            }
            serde_json::Value::Object(fields) => {
                for (key, item) in fields {
                    if !skip.contains(&key.as_str()) {
                        strings_under(item, skip, out);
                    }
                }
            }
            _ => {}
        }
    }

    #[test]
    fn no_pre_reveal_field_of_a_blank_card_view_carries_its_hidden_text() {
        let cards = blank_shapes();
        assert_eq!(8, cards.len(), "every shape parsed: {cards:?}");
        for card in &cards {
            let view = serde_json::to_value(CardView::from(card)).unwrap();
            let mut shown = Vec::new();
            strings_under(
                &view,
                &[
                    "back",
                    "back_runs",
                    "back_units",
                    "answer_steps",
                    "front_steps",
                    "note",
                    "revealed_alt",
                ],
                &mut shown,
            );
            for hidden in &card.back {
                assert!(
                    shown.iter().all(|text| !text.contains(hidden.as_str())),
                    "{:?} shows its answer {hidden:?} before reveal: {view}",
                    card.front
                );
            }
            assert!(
                shown
                    .iter()
                    .all(|text| !text.contains(crate::parser::ANSWER)),
                "{:?}: the fill marker is a reveal-only signal: {view}",
                card.front
            );
        }
    }

    #[test]
    fn every_blank_card_view_carries_one_front_step_per_own_blank_with_the_filled_run_marked() {
        let cards = blank_shapes();
        let view_of = |needle: &str| {
            cards
                .iter()
                .filter(|card| card.back.iter().any(|hidden| hidden == needle))
                .map(CardView::from)
                .next()
                .unwrap_or_else(|| panic!("a card asking {needle}"))
        };
        let answers = |runs: &[InlineRun]| -> Vec<String> {
            runs.iter()
                .filter(|run| run.answer)
                .map(|run| run.text.clone())
                .collect()
        };
        let single = view_of("lunate");
        assert_eq!(1, single.front_steps.len(), "{:?}", single.front_steps);
        let step = &single.front_steps[0];
        assert_eq!("anatomy\nthe lunate sits beside the ⬚ ⬚", step.front);
        assert_eq!(vec!["lunate"], answers(&step.front_runs));
        assert!(step.front_units.is_none(), "{:?}", step.front_units);

        let heading = view_of("genesis committee");
        assert_eq!(
            vec!["genesis committee"],
            answers(&heading.front_steps[0].front_runs),
            "a span on the heading line fills in place"
        );

        let group = view_of("alpha");
        assert_eq!(
            vec![vec!["alpha"], vec!["alpha", "gamma"]],
            group
                .front_steps
                .iter()
                .map(|step| answers(&step.front_runs))
                .collect::<Vec<_>>(),
            "a group fills one more member per step"
        );

        let rect = view_of("lunate");
        let rect = cards
            .iter()
            .filter(|card| card.back == ["lunate"] && !card.images.is_empty())
            .map(CardView::from)
            .next()
            .unwrap_or_else(|| panic!("the rect card; single was {single:?}, rect {rect:?}"));
        assert_eq!(1, rect.front_steps.len(), "{:?}", rect.front_steps);
        assert_eq!("name the parts", rect.front_steps[0].front);
        assert!(answers(&rect.front_steps[0].front_runs).is_empty());
        assert_eq!(
            RegionRole::Asked,
            rect.images[0].regions[0].role,
            "the rect rides the question side: {:?}",
            rect.images
        );

        let math = view_of("4ac");
        let run = math.front_steps[0]
            .front_runs
            .iter()
            .find(|run| run.math.is_some())
            .expect("the formula run");
        assert_eq!(
            ("solve\nx = 4ac + b^2", "x = 4ac + b^2"),
            (math.front_steps[0].front.as_str(), run.text.as_str()),
            "the reserved answer marker must not cross the client wire"
        );
        assert!(
            run.math.as_ref().is_some_and(|math| math.svg.is_some()),
            "the filled formula renders: {:?}",
            run.math
        );
        assert!(!run.answer, "the box inside the formula is the mark");

        let diagram = view_of("Cache");
        let [
            ContentUnit::Sentence { .. },
            ContentUnit::Diagram {
                regions,
                revealed_alt,
                ..
            },
        ] = diagram.front_units.as_deref().unwrap_or_default()
        else {
            panic!(
                "the masked fence projects as a diagram: {:?}",
                diagram.front_units
            );
        };
        assert_eq!(2, regions.len(), "asked plus sibling: {regions:?}");
        assert_eq!(&Some("diagram labels: …, Cache".to_string()), revealed_alt);
        assert_eq!(1, diagram.front_steps.len());
        assert!(
            matches!(
                diagram.front_steps[0].front_units.as_deref(),
                Some([ContentUnit::Sentence { .. }, ContentUnit::Diagram { .. }])
            ),
            "a step resolves the fence through the same record: {:?}",
            diagram.front_steps[0].front_units
        );
    }

    fn question_runs<'a>(
        units: Option<&'a [ContentUnit]>,
        runs: &'a [InlineRun],
    ) -> Vec<&'a InlineRun> {
        fn walk<'a>(units: &'a [ContentUnit], out: &mut Vec<&'a InlineRun>) {
            for unit in units {
                match unit {
                    ContentUnit::Sentence { runs, .. } => out.extend(runs),
                    ContentUnit::Table { header, rows, .. } => {
                        out.extend(header.iter().chain(rows.iter().flatten()).flatten());
                    }
                    ContentUnit::Checklist { items } => {
                        out.extend(items.iter().flat_map(|item| &item.runs));
                    }
                    ContentUnit::Quote { units } => walk(units, out),
                    ContentUnit::Code { .. } | ContentUnit::Diagram { .. } => {}
                }
            }
        }
        match units {
            Some(units) => {
                let mut out = Vec::new();
                walk(units, &mut out);
                out
            }
            None => runs.iter().collect(),
        }
    }

    #[test]
    fn each_hole_in_reading_order_fills_with_the_answer_line_its_hole_step_names() {
        let cards = parse(
            "## reversed
alpha beta gamma
<!-- blank: span [g] hidden=\"gamma\" b:a1b2c3 -->
<!-- blank: span [g] hidden=\"alpha\" b:d4e5f6 -->

## lines
alpha first
beta **second** and `gamma`
<!-- blank: span [g] hidden=\"gamma\" b:a1b2c3 -->
<!-- blank: span [g] hidden=\"second\" b:d4e5f6 -->
<!-- blank: span [g] hidden=\"alpha\" b:e5f6a7 -->

## table
| a | b |
| --- | --- |
| alpha | beta |
<!-- blank: span [g] hidden=\"beta\" b:a1b2c3 -->
<!-- blank: span [g] hidden=\"alpha\" b:d4e5f6 -->

## quote
> alpha said beta
<!-- blank: span [g] hidden=\"beta\" b:a1b2c3 -->
<!-- blank: span [g] hidden=\"alpha\" b:d4e5f6 -->

## list
- alpha
- beta
<!-- blank: span [g] hidden=\"beta\" b:a1b2c3 -->
<!-- blank: span [g] hidden=\"alpha\" b:d4e5f6 -->
",
        );
        let mut checked = Vec::new();
        for card in &cards {
            let view = CardView::from(card);
            let label = &view.front;
            assert!(!view.hole_steps.is_empty(), "{label}: no hole steps");
            let holes: usize = question_runs(view.front_units.as_deref(), &view.front_runs)
                .iter()
                .filter(|run| !run.answer)
                .map(|run| run.text.matches(crate::parser::BLANK).count())
                .sum();
            assert_eq!(view.hole_steps.len(), holes, "{label}: hole count");
            let last = view.front_steps.last().expect("a blank card has steps");
            let filled: Vec<&str> = question_runs(last.front_units.as_deref(), &last.front_runs)
                .into_iter()
                .filter(|run| run.answer)
                .map(|run| run.text.as_str())
                .collect();
            let graded: Vec<&str> = view
                .hole_steps
                .iter()
                .map(|step| view.back[*step].as_str())
                .collect();
            assert_eq!(graded, filled, "{label}: fill order");
            checked.push(view.hole_steps);
        }
        assert_eq!(
            vec![
                vec![1, 0],
                vec![2, 1, 0],
                vec![1, 0],
                vec![1, 0],
                vec![1, 0]
            ],
            checked
        );
    }

    #[test]
    fn a_blank_cards_structural_front_steps_consume_the_reserved_answer_marker() {
        let cards = parse(
            "## Complete
```rust
let alpha = 1;
```
<!-- blank: span hidden=\"alpha\" b:a1b2c3 -->

## solve
$$
x = 4ac + b^2
$$
<!-- blank: span hidden=\"4ac\" b:a1b2c3 -->

## recall
```text
x
```
the lunate sits here
<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->
",
        );
        let steps: Vec<(String, FrontStep)> = cards
            .iter()
            .map(|card| {
                (
                    card.back.join(" "),
                    CardView::from(card).front_steps[0].clone(),
                )
            })
            .collect();
        let mut leaks = Vec::new();
        for (asked, step) in &steps {
            let mut strings = Vec::new();
            strings_under(&serde_json::to_value(step).unwrap(), &[], &mut strings);
            leaks.extend(
                strings
                    .into_iter()
                    .filter(|text| text.contains(crate::parser::ANSWER))
                    .map(|text| format!("{asked}: {text}")),
            );
        }
        assert!(
            leaks.is_empty(),
            "reserved parser markers must not reach structural client fields: {leaks:#?}"
        );

        let (_, code) = &steps[0];
        assert_eq!("Complete\n```rust\nlet alpha = 1;\n```", code.front);
        assert!(
            matches!(
                code.front_units.as_deref(),
                Some([ContentUnit::Sentence { .. }, ContentUnit::Code { lines }]) if lines == &["let alpha = 1;"]
            ),
            "{:?}",
            code.front_units
        );

        let (_, display) = &steps[1];
        assert_eq!("solve\n$$\nx = 4ac + b^2\n$$", display.front);
        let Some(
            [
                ContentUnit::Sentence { .. },
                ContentUnit::Sentence { text, runs },
            ],
        ) = display.front_units.as_deref()
        else {
            panic!(
                "the display block is a math sentence: {:?}",
                display.front_units
            );
        };
        assert_eq!("x = 4ac + b^2", text);
        assert!(
            runs[0].math.as_ref().is_some_and(|math| math.svg.is_some()),
            "the display fill renders boxed: {:?}",
            runs[0].math
        );

        let (_, prose) = &steps[2];
        let Some(
            [
                ContentUnit::Sentence { .. },
                ContentUnit::Code { .. },
                ContentUnit::Sentence { text, runs },
            ],
        ) = prose.front_units.as_deref()
        else {
            panic!("a fence then prose: {:?}", prose.front_units);
        };
        assert_eq!("the lunate sits here", text);
        assert!(
            runs.iter().any(|run| run.answer && run.text == "lunate"),
            "{runs:?}"
        );
    }

    #[test]
    fn rects_revealed_marks_the_rect_step_and_every_later_step_only() {
        let rows = [
            (
                "rect first in a mixed group",
                "## name\n![](hand.png)\n<!-- blank: rect [g] x=1 y=1 width=2 height=2 hidden=\"lunate\" b:a1b2c3 -->\nthe hamate is a bone\n<!-- blank: span [g] hidden=\"hamate\" b:d4e5f6 -->\n",
                vec![vec![true, true]],
            ),
            (
                "span first in a mixed group",
                "## name\nthe hamate is a bone\n<!-- blank: span [g] hidden=\"hamate\" b:d4e5f6 -->\n![](hand.png)\n<!-- blank: rect [g] x=1 y=1 width=2 height=2 hidden=\"lunate\" b:a1b2c3 -->\n",
                vec![vec![false, true]],
            ),
            (
                "a second rect after a span keeps the first rect's step",
                "## name\n![](hand.png)\n<!-- blank: rect [g] x=1 y=1 width=2 height=2 hidden=\"lunate\" b:a1b2c3 -->\nthe hamate is a bone\n<!-- blank: span [g] hidden=\"hamate\" b:d4e5f6 -->\n![](foot.png)\n<!-- blank: rect [g] x=1 y=1 width=2 height=2 hidden=\"talus\" b:a7b8c9 -->\n",
                vec![vec![true, true]],
            ),
            (
                "spans only",
                "## q\nalpha beta\n<!-- blank: span hidden=\"alpha\" b:a1b2c3 -->\n<!-- blank: span hidden=\"beta\" b:d4e5f6 -->\n",
                vec![vec![false], vec![false]],
            ),
        ];
        for (label, text, expected) in rows {
            let flags: Vec<Vec<bool>> = parse(text)
                .iter()
                .map(|card| {
                    CardView::from(card)
                        .front_steps
                        .iter()
                        .map(|step| step.rects_revealed)
                        .collect()
                })
                .collect();
            assert_eq!(expected, flags, "{label}");
        }
    }

    #[test]
    fn a_blank_cards_heading_stays_its_own_front_unit_beside_a_structural_block() {
        let cards = parse(
            "## Fence heading
the lunate sits here
<!-- blank: span hidden=\"lunate\" b:a1b2c3 -->
```text
x
```

## Math heading
the hamate sits here
<!-- blank: span hidden=\"hamate\" b:d4e5f6 -->
$$
x = 1
$$
",
        );
        assert_eq!(2, cards.len(), "{cards:?}");
        for (card, heading) in cards.iter().zip(["Fence heading", "Math heading"]) {
            let view = CardView::from(card);
            let mut surfaces = vec![("front".to_string(), view.front_units.clone())];
            surfaces.extend(
                view.front_steps
                    .iter()
                    .enumerate()
                    .map(|(index, step)| (format!("step {index}"), step.front_units.clone())),
            );
            for (surface, units) in surfaces {
                let first = units.as_deref().and_then(|units| units.first());
                assert!(
                    matches!(first, Some(ContentUnit::Sentence { text, .. }) if text == heading),
                    "{heading} {surface}: the heading must be its own first unit: {units:?}"
                );
            }
        }
    }

    #[test]
    fn a_blank_cards_front_math_hole_renders_through_the_hole_substitution() {
        let cards = parse(
            "## Use $a + b$ here
<!-- blank: span hidden=\"a\" b:a1b2c3 -->
<!-- blank: span hidden=\"b\" b:d4e5f6 -->
",
        );
        let view = CardView::from(&cards[0]);
        assert_eq!("Use ⍰ + ⬚ here", view.front);
        let math = view.front_runs[1].math.as_ref().expect("a math run");
        assert!(math.svg.is_some(), "{:?}", math.error);
    }

    /// The end of the path the parser starts: a hole cut from a formula
    /// reaches the client as a rendered math run, not as the characters the
    /// author typed. Without this the learner reveals `\pm` and reads source.
    #[test]
    fn a_revealed_math_span_carries_a_rendered_run() {
        for (label, body, expected_back) in [
            (
                "atom span",
                "$x = a + b$\n<!-- blank: span hidden=\"a\" b:a1b2c3 -->",
                "a",
            ),
            (
                "whole-formula span",
                "$x = a + b$\n<!-- blank: span hidden=\"x = a + b\" b:a1b2c3 -->",
                "x = a + b",
            ),
        ] {
            let source = format!(
                "---\nid: deck-0000000000000000000000000\n---\n# M\n## formula\n{body}\n<!-- id: card-regionregionregionregionre -->\n"
            );
            let deck = crate::parser::parse("m.md", &source)
                .unwrap_or_else(|e| panic!("{label}: deck parses: {e}"));
            let view = CardView::from(&deck.cards[0]);
            assert_eq!(
                view.back,
                [expected_back],
                "{label}: grading content stays plain"
            );
            let run = &view.back_runs[0][0];
            assert_eq!(expected_back, run.text, "{label}: run text stays plain");
            assert!(
                run.math.as_ref().is_some_and(|math| math.svg.is_some()),
                "{label}: a math-classed span must reveal rendered, got {:?}",
                run.math
            );
        }
    }

    #[test]
    fn card_view_projects_math_across_every_card_surface() {
        let card = Card::plain(
            std::sync::Arc::from("deck.md"),
            "Find $x^2$".to_string(),
            vec![
                "$$x^2$$".to_string(),
                "```".to_string(),
                "$x^2$".to_string(),
                "```".to_string(),
            ],
            vec![crate::card::Note::plain("Remember $x^2$.".to_string())],
            1,
        );
        let view = CardView::from(&card);
        assert_eq!(view.front, "Find x^2");
        assert!(view.front_runs[1].math.is_some());
        assert_eq!(view.back[0], "x^2");
        assert!(view.back_runs[0][0].math.as_ref().unwrap().display);
        assert_eq!(view.back[2], "$x^2$");
        assert!(view.back_runs[2].iter().all(|run| run.math.is_none()));
        let [ContentUnit::Sentence { runs, .. }] = view.note[0].units.as_slice() else {
            panic!("note should remain a sentence");
        };
        assert!(runs.iter().any(|run| run.math.is_some()));
    }

    #[test]
    fn one_card_view_renders_one_copy_of_a_repeated_formula() {
        let card = Card::plain(
            std::sync::Arc::from("deck.md"),
            "$x^2$".to_string(),
            vec!["$x^2$".to_string()],
            vec![crate::card::Note::plain("$x^2$".to_string())],
            1,
        );
        let before = crate::math::thread_render_count();
        let view = CardView::from(&card);
        assert_eq!(crate::math::thread_render_count() - before, 1);
        assert!(view.front_runs[0].math.is_some());
    }

    #[test]
    fn card_view_structures_the_note_and_flags_a_reshape() {
        let mut cards =
            parse("## q\nan answer\n> [!NOTE]\n> Intro here.\n> ```\n> let x = 1;\n> ```\n");
        let plain = CardView::from(&cards[0]);
        assert_eq!(
            plain.note,
            [NoteView {
                badge: crate::card::Badge::Note,
                units: vec![
                    ContentUnit::Sentence {
                        text: "Intro here.".into(),
                        runs: crate::inline::parse_inline("Intro here."),
                    },
                    ContentUnit::Code {
                        lines: vec!["let x = 1;".into()]
                    },
                ],
            }],
            "one badged blockquote is one note, and its badge rides the units"
        );
        assert!(!plain.reshaped, "an authored back is not a reshape");
        assert_eq!(plain.back, ["an answer"]);

        cards[0].display_back = Some(vec!["a reshaped answer".into()]);
        let reshaped = CardView::from(&cards[0]);
        assert!(reshaped.reshaped);
        assert_eq!(
            reshaped.back,
            ["a reshaped answer"],
            "back shows the reshape"
        );
    }

    #[test]
    fn an_edited_card_ignores_its_stale_format_reshape() {
        let dir = tempfile::tempdir().unwrap();
        let mut card = parse("## q\nthe authored answer\n").remove(0);
        let id = card.id().unwrap();
        let mut cache = AugmentCache::open(dir.path().join("deck1.json"));
        cache.set_format(
            &id,
            crate::augment::Format {
                back: vec!["a stale reshaped line".into()],
                ..Default::default()
            },
            card.format_fingerprint() ^ 1,
        );

        cache.apply_format(&mut card);
        let stale = CardView::from(&card);
        assert!(!stale.reshaped);
        assert_eq!(["the authored answer"], stale.back.as_slice());

        let mut fresh = card.clone();
        cache.set_format(
            &id,
            crate::augment::Format {
                back: vec!["a fresh reshaped line".into()],
                ..Default::default()
            },
            fresh.format_fingerprint(),
        );
        cache.apply_format(&mut fresh);
        let fresh = CardView::from(&fresh);
        assert!(fresh.reshaped);
        assert_eq!(["a fresh reshaped line"], fresh.back.as_slice());
    }

    #[test]
    fn card_view_carries_all_raw_at_locators_in_authored_order() {
        let cards = parse(
            "## q\n\
             a\n\
             <!-- at: src:lib.rs:10-20 -->\n\
             <!-- at: src:store.rs:30-40 -->\n",
        );
        let view = CardView::from(&cards[0]);
        let locators: Vec<&str> = view.citations.iter().map(|c| c.locator.as_str()).collect();
        assert_eq!(locators, ["src:lib.rs:10-20", "src:store.rs:30-40"]);
        assert!(
            view.citations
                .iter()
                .all(|c| c.excerpt.is_none() && c.error.is_none()),
            "a bare projection resolves nothing"
        );
    }

    #[test]
    fn the_review_state_resolves_the_current_cards_citations_through_its_decks_roots() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alix.toml"), "").unwrap();
        std::fs::create_dir(dir.path().join("decks")).unwrap();
        std::fs::write(
            dir.path().join("source.rs"),
            "fn live() {}\nfn other() {}\n",
        )
        .unwrap();
        let deck_path = dir.path().join("decks/d.md");
        std::fs::write(
            &deck_path,
            "---\nformat-version: 1\nid: \"deck-livecited1\"\ncite:\n  - src: .\n---\n\
             ## q\na\n<!-- at: src:source.rs:1 -->\n",
        )
        .unwrap();
        crate::source::stamp_citations(&deck_path).unwrap();
        let deck = crate::deck::Deck::load(&deck_path).unwrap();
        let (mut store, augment, _store_dir) = fixtures();
        let mut cards = deck.cards.clone();
        cards[0].token = Some(std::sync::Arc::from("tok1"));
        let session = session_at(cards, &mut store, Depth::Recall, NOW);

        let roots = std::collections::HashMap::from([(
            "deck-livecited1".to_string(),
            crate::cite::CitationRoots::for_deck(&deck),
        )]);
        let resolved = state(&session, &store, &augment, &roots, Some(NOW));
        let citation = &resolved.card.expect("a current card").citations[0];
        assert_eq!("src:source.rs:1", citation.locator);
        assert_eq!(None, citation.error, "the live line resolves");
        assert_eq!(
            Some(vec![ExcerptLine {
                n: 1,
                text: "fn live() {}".to_string()
            }]),
            citation
                .excerpt
                .as_ref()
                .map(|excerpt| excerpt.lines.clone()),
            "the excerpt is the cited line"
        );

        let bare = state(&session, &store, &augment, &Default::default(), Some(NOW));
        let citation = &bare.card.expect("a current card").citations[0];
        assert!(
            citation.excerpt.is_none() && citation.error.is_none(),
            "without the deck's roots nothing resolves: {citation:?}"
        );
    }

    const FOUR: &str = "## q1\na1\n## q2\na2\n## q3\na3\n## q4\na4\n";

    #[test]
    fn choices_appear_only_at_recognize_or_the_introduction_bar() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(FOUR);
        seen(&mut store, &cards);
        arm(&mut augment, &cards);

        let recall = session_at(cards.clone(), &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&recall, &store, &augment, &Default::default(), Some(NOW)).choices,
            None
        );

        let recognize = session_at(cards.clone(), &mut store, Depth::Recognize, NOW);
        let options = state(&recognize, &store, &augment, &Default::default(), Some(NOW))
            .choices
            .expect("cached distractors arm the Recognize pick");
        assert_eq!(options.len(), crate::choice::NUM_OPTIONS);

        let mut fresh_store = Store::open(_dir.path().join("fresh.json")).unwrap();
        let empty_augment = AugmentCache::open(_dir.path().join("empty.json"));
        let introduction = session_at(cards.clone(), &mut fresh_store, Depth::Recall, NOW);
        let bare = state(
            &introduction,
            &fresh_store,
            &empty_augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(bare.introducing);
        assert_eq!(bare.choices, None, "no distractors, no introduction pick");

        let armed = state(
            &introduction,
            &fresh_store,
            &augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(armed.choices.is_some(), "full distractors arm the pick");

        let skipping = Session::new(
            cards,
            &mut fresh_store,
            Box::new(Fsrs::default()),
            SessionOptions {
                depth: Depth::Recall,
                skip_introduction: true,
                ..Default::default()
            },
            NOW,
        );
        let graded = state(
            &skipping,
            &fresh_store,
            &augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(
            !graded.introducing,
            "skipping introduction: the fresh card is served for a grade"
        );
        assert_eq!(
            graded.choices, None,
            "skipping introduction: no introduction pick at Recall, distractors or not"
        );
    }

    #[test]
    fn a_recognize_card_with_no_buildable_pick_falls_back_to_flip() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## lone q\nlone a\n");
        seen(&mut store, &cards);
        let recognize = session_at(cards, &mut store, Depth::Recognize, NOW);
        let s = state(&recognize, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(s.choices, None, "no siblings, no pick");
        assert_eq!(s.mode, Mode::Flip, "a choiceless Recognize card is a flip");
    }

    const TABLE_DECK: &str = "| w | m |\n|---|---|\n| a | alpha | <!-- r:aaaaaa -->\n| b | beta | <!-- r:bbbbbb -->\n| c | gamma | <!-- r:cccccc -->\n| d | delta | <!-- r:dddddd -->\n<!-- cards -->\n<!-- id: card-9w2c7x4k1m8q3z5t0v6b2n4d8f -->\n";

    #[test]
    fn a_table_card_samples_its_column_without_any_authored_or_cached_source() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parser::parse_str("deck.md", TABLE_DECK).unwrap();
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let question = current_question(&session, &store, &augment).expect("a sampled pick");
        assert_eq!(4, question.options.len());
        let column = ["alpha", "beta", "gamma", "delta"];
        assert!(
            question
                .options
                .iter()
                .all(|option| column.contains(&option.as_str())),
            "every option comes from the meaning column: {:?}",
            question.options
        );
        let distinct: std::collections::HashSet<&str> =
            question.options.iter().map(String::as_str).collect();
        assert_eq!(4, distinct.len(), "four distinct column values");
    }

    #[test]
    fn a_cached_ai_source_outranks_column_sampling() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parser::parse_str("deck.md", TABLE_DECK).unwrap();
        seen(&mut store, &cards);
        arm(&mut augment, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let question = current_question(&session, &store, &augment).expect("an AI pick");
        for (index, option) in question.options.iter().enumerate() {
            if index != question.correct {
                assert!(
                    option.starts_with('w'),
                    "a cached distractor, not a column value: {option:?}"
                );
            }
        }
    }

    #[test]
    fn an_unbuildable_ai_cache_falls_back_to_table_column_sampling() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parser::parse_str("deck.md", TABLE_DECK).unwrap();
        seen(&mut store, &cards);
        for card in &cards {
            augment.set_distractors(
                &card.id().unwrap(),
                vec!["only one usable distractor".into()],
                card.content_fingerprint,
            );
        }
        assert!(crate::depth::deck_recognizable(
            &cards,
            &augment,
            &crate::choice::ColumnPools::new(&cards),
        ));
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);

        let question = current_question(&session, &store, &augment)
            .expect("the buildable table column must backstop an incomplete AI cache");

        assert_eq!(4, question.options.len());
    }

    #[test]
    fn authored_distractors_replace_ai_choices_at_recognize() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(
            "## capital\n- [x] Paris\n- [ ] London\n- [ ] Berlin\n<!-- choices: single -->\n",
        );
        seen(&mut store, &cards);
        arm(&mut augment, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let question = current_question(&session, &store, &augment).expect("an authored pick");
        assert_eq!(3, question.options.len());
        assert_eq!("Paris", question.options[question.correct]);
        assert!(
            question
                .options
                .iter()
                .all(|option| !option.starts_with('w'))
        );
    }

    #[test]
    fn a_cooled_card_coming_back_cannot_regrade_the_pick_shown_for_another() {
        use crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS;
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(
            "## bottom layer\nUnit\n## middle layer\nintegration\n## top layer\nend-to-end\n",
        );
        seen(&mut store, &cards);
        for (card, distractors) in cards.iter().zip([
            ["Acceptance", "Smoke", "Manual"],
            ["component", "contract", "system"],
            ["load", "regression", "exploratory"],
        ]) {
            augment.set_distractors(
                &card.id().unwrap(),
                distractors.iter().map(|d| d.to_string()).collect(),
                card.content_fingerprint,
            );
        }
        // After the introduction cooldown from `seen`'s T0, so the met cards are due.
        let now = T0 + DEFAULT_INTRODUCTION_COOLDOWN_MS + 60_000;
        let mut session = session_at(cards, &mut store, Depth::Recognize, now);

        // Miss the first hole, which floors it and moves the learner to the next.
        session.grade(&mut store, crate::scheduler::Grade::Fail, now);
        let shown = current_question(&session, &store, &augment).expect("a pick");
        let displayed = shown.options.clone();
        let picked = shown.correct;

        // The floored hole comes back off cooldown. Reading state must not swap
        // the card underneath the learner: the client still shows `displayed`
        // and gets only an index back, so a swap regrades one card's pick
        // against another card's answer key.
        let shown_card = session.current().and_then(|c| c.id());
        session.poll(&mut store, now + DEFAULT_INTRODUCTION_COOLDOWN_MS);

        // Asserting on `passed` alone is not enough: two questions can put the
        // answer at the same index, hiding the swap behind a coincidence.
        assert_eq!(
            shown_card,
            session.current().and_then(|c| c.id()),
            "the card being graded must be the card the learner was shown"
        );
        let feedback = choose(&session, &store, &augment, picked).expect("feedback");
        assert!(
            feedback.passed,
            "learner saw {displayed:?} and picked {picked}, server flagged {} correct",
            feedback.correct
        );
    }

    #[test]
    fn every_card_marks_its_own_authored_answer_correct() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(
            "## bottom layer\nUnit\n## middle layer\nintegration\n## top layer\nend-to-end\n",
        );
        seen(&mut store, &cards);
        // Cached sets copied from a real deck, per card.
        let per_hole = [
            ("Unit", ["Acceptance", "Smoke", "Manual"]),
            ("integration", ["component", "contract", "system"]),
            ("end-to-end", ["load", "regression", "exploratory"]),
        ];
        for (card, (_, distractors)) in cards.iter().zip(per_hole.iter()) {
            augment.set_distractors(
                &card.id().unwrap(),
                distractors.iter().map(|d| d.to_string()).collect(),
                card.content_fingerprint,
            );
        }
        assert_eq!(3, cards.len(), "three cards");

        for (index, (answer, _)) in per_hole.iter().enumerate() {
            let session = session_at(
                vec![cards[index].clone()],
                &mut store,
                Depth::Recognize,
                NOW,
            );
            let q = current_question(&session, &store, &augment).expect("a pick");
            assert_eq!(
                *answer, q.options[q.correct],
                "hole {index}: options {:?} flagged {} correct",
                q.options, q.correct
            );
        }
    }

    #[test]
    fn the_displayed_answer_still_passes_after_the_session_is_polled() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(
            "## capital\n- [x] Paris\n- [ ] London\n- [ ] Berlin\n<!-- choices: single -->\n",
        );
        seen(&mut store, &cards);
        let mut session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let shown = current_question(&session, &store, &augment).expect("a pick");
        // The learner clicks the option the client is displaying as the answer.
        let picked = shown.correct;

        // Reading session state must not reshuffle the question underneath the
        // learner: the client keeps the options it already rendered and only
        // receives an index back.
        session.poll(&mut store, NOW + 1);

        let feedback = choose(&session, &store, &augment, picked).expect("feedback");
        assert!(
            feedback.passed,
            "picking the displayed answer must pass; options were {:?}, server now says {} is correct",
            shown.options, feedback.correct
        );
    }

    #[test]
    fn authored_choices_vary_between_study_sessions() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(
            "## capital\n- [x] Paris\n- [ ] London\n- [ ] Berlin\n<!-- choices: single -->\n",
        );
        seen(&mut store, &cards);
        let first = current_question(
            &session_at(cards.clone(), &mut store, Depth::Recognize, NOW),
            &store,
            &augment,
        )
        .expect("an authored pick")
        .options;

        let later_session_varies = (1..12).any(|offset| {
            current_question(
                &session_at(cards.clone(), &mut store, Depth::Recognize, NOW + offset),
                &store,
                &augment,
            )
            .expect("an authored pick")
            .options
                != first
        });
        assert!(
            later_session_varies,
            "a fresh study session must not repeat a memorized option order"
        );
    }

    #[test]
    fn authored_distractors_drive_the_never_seen_introduction_attempt() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(
            "## capital\n- [x] Paris\n- [ ] London\n- [ ] Berlin\n<!-- choices: single -->\n",
        );
        // AI distractors exist in the cache but must be ignored for an authored card.
        arm(&mut augment, &cards);
        // Never seen (no `seen(...)`) and depth is Recall, not Recognize: this is the
        // first-meeting introduction attempt, which must still use the authored options.
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        let question = current_question(&session, &store, &augment)
            .expect("introduction MC from authored options");
        assert_eq!(
            3,
            question.options.len(),
            "authored options, not padded to the AI four"
        );
        assert_eq!("Paris", question.options[question.correct]);
    }

    #[test]
    fn state_options_and_choose_agree_and_hold_still() {
        let (mut store, mut augment, _dir) = fixtures();
        let cards = parse(FOUR);
        seen(&mut store, &cards);
        arm(&mut augment, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);

        let question = current_question(&session, &store, &augment).expect("a pick");
        let served = state(&session, &store, &augment, &Default::default(), Some(NOW));
        let shown = served.choices.as_ref().expect("options");
        assert_eq!(shown, &question.options, "state serves the same options");
        assert_eq!(
            served.choice_runs.as_ref().map(Vec::len),
            Some(question.options.len())
        );
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).choices,
            Some(question.options.clone())
        );

        let right = choose(&session, &store, &augment, question.correct).expect("feedback");
        assert!(right.passed);
        assert_eq!(right.correct, question.correct);
        let wrong_index = (question.correct + 1) % question.options.len();
        let wrong = choose(&session, &store, &augment, wrong_index).expect("feedback");
        assert!(!wrong.passed);
        assert_eq!(wrong.correct, question.correct, "feedback names the answer");
    }

    #[test]
    fn check_typed_fails_a_grouped_card_answered_only_in_part() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse(
            "## carpals\nThe scaphoid and the lunate.\n<!-- blank: span [w] hidden=\"scaphoid\" b:a1b2c3 -->\n<!-- blank: span [w] hidden=\"lunate\" b:d4e5f6 -->\n",
        );
        assert_eq!(1, cards.len(), "one grouped card");
        assert_eq!(2, cards[0].back.len(), "asking two spans");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
        let feedback = check_typed(&session, &["scaphoid".to_string()]).expect("feedback");
        assert!(
            !feedback.passed,
            "one submitted line cannot pass a two-span card"
        );
    }

    #[test]
    fn a_quotation_is_not_part_of_the_typed_target() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## q\nthe answer's own prose\n> a quoted passage\n> its second line\n");
        assert_eq!(
            3,
            cards[0].back.len(),
            "the quote is answer content and stays in back: {:?}",
            cards[0].back
        );
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback =
            check_typed(&session, &["the answer's own prose".to_string()]).expect("feedback");
        assert!(
            feedback.passed,
            "typing the answer's prose passes without transcribing the quotation: {:?}",
            feedback.results
        );
        assert_eq!(
            1,
            feedback.results.len(),
            "one gradeable line, not three: {:?}",
            feedback.results
        );
    }

    #[test]
    fn a_blank_submission_never_proves_reconstruction_of_a_quote_only_answer() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## q\n> the whole answer is a quotation\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &[String::new()]).expect("feedback");
        assert!(
            !feedback.passed,
            "a blank submission must not prove reconstruction: {:?}",
            feedback.results
        );
    }

    #[test]
    fn a_leading_quotation_does_not_shift_the_typed_fields() {
        let (mut store, _augment, _dir) = fixtures();
        let cards =
            parse("## q\n> a quoted passage\nthe answer's own prose\n<!-- reveal: line -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback =
            check_typed(&session, &["the answer's own prose".to_string()]).expect("feedback");
        assert!(
            feedback.passed,
            "the one gradeable line is asked in the one field: {:?}",
            feedback.results
        );
        assert_eq!(
            1,
            feedback.results.len(),
            "a quotation owns no typed field, so it owes no result"
        );

        let padded = vec![String::new(), "the answer's own prose".to_string()];
        let feedback = check_typed(&session, &padded).expect("feedback");
        assert!(
            !feedback.passed,
            "a field for the quotation is one field too many, not a blank to skip: {:?}",
            feedback.results
        );
    }

    #[test]
    fn a_blank_answer_that_is_a_greater_than_sign_is_exact_text_not_a_quote() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse(
            "## comparison\nleft > right\n<!-- blank: span hidden=\">\" boundary=char b:a1b2c3 -->\n",
        );
        assert!(cards[0].is_blank_card(), "the parser produced a blank card");
        assert_eq!([">"], cards[0].back.as_slice());
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &[">".to_string()]).expect("feedback");
        assert!(
            feedback.passed,
            "the literal hidden span must remain gradeable: {:?}",
            feedback.results
        );
    }

    /// Under `reveal: line` the client sends one field per gradeable line, so
    /// a quotation anywhere in the answer must neither claim a field nor shift
    /// which expected line the next field is graded against.
    #[test]
    fn a_quotation_owns_no_typed_field_wherever_it_sits() {
        let rows: Vec<(&str, &str)> = vec![
            ("> quoted\nalpha\nbeta", "a quotation first"),
            (
                "alpha\n> quoted\nbeta",
                "a quotation between the gradeable lines",
            ),
            ("alpha\nbeta\n> quoted", "a quotation last"),
            (
                "alpha\n> quoted\n> still quoted\nbeta",
                "a two-line quotation is one block and still no field",
            ),
        ];
        for (back, why) in rows {
            let (mut store, _augment, _dir) = fixtures();
            let cards = parse(&format!("## q\n{back}\n<!-- reveal: line -->\n"));
            seen(&mut store, &cards);
            let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

            let feedback = check_typed(&session, &["alpha".to_string(), "beta".to_string()])
                .expect("feedback");
            assert!(feedback.passed, "{why}: {:?}", feedback.results);
            assert_eq!(
                2,
                feedback.results.len(),
                "{why}: one result per gradeable line"
            );

            let swapped = check_typed(&session, &["beta".to_string(), "alpha".to_string()])
                .expect("feedback");
            assert!(
                !swapped.passed,
                "{why}: the fields are ordered, so a swap must not pass: {:?}",
                swapped.results
            );
        }
    }

    #[test]
    fn a_typeline_check_returns_only_the_prefix_the_learner_has_attempted() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## q\none\ntwo\n<!-- reveal: line -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &["one".to_string()]).expect("feedback");
        assert_eq!(
            1,
            feedback.results.len(),
            "the client decides from the result count whether another field is owed: {:?}",
            feedback.results
        );
        assert!(!feedback.passed, "one line cannot finish a two-line answer");
    }

    #[test]
    fn a_typeline_surplus_input_is_a_failed_result_not_a_silent_pass() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## q\none\ntwo\n<!-- reveal: line -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(
            &session,
            &["one".to_string(), "two".to_string(), "surplus".to_string()],
        )
        .expect("feedback");
        assert!(
            !feedback.passed,
            "surplus input was silently accepted as a correct complete answer: {:?}",
            feedback.results
        );
        assert_eq!(3, feedback.results.len(), "one result per line sent");
        assert_eq!("", feedback.results[2].expected);
        assert!(!feedback.results[2].passed);

        // A BLANK surplus line grades as passing on its own (nothing against
        // nothing), so completeness has to be measured on what was sent, not
        // on the prefix the answer could absorb.
        let blank_surplus = check_typed(
            &session,
            &["one".to_string(), "two".to_string(), String::new()],
        )
        .expect("feedback");
        assert!(
            blank_surplus.results.iter().all(|r| r.passed),
            "every result passes on its own: {:?}",
            blank_surplus.results
        );
        assert!(
            !blank_surplus.passed,
            "and the card still does not complete, because a field too many is \
             a client out of step: {:?}",
            blank_surplus.results
        );
    }

    /// One card, one answer space. A typed mode grades exact words, so every
    /// answer-bearing field it is served must be the deck's own: serving the
    /// reshape while grading the authored answer is the split that let an
    /// unvalidated relabel become the target.
    #[test]
    fn a_typed_mode_is_served_the_authored_answer_and_a_reveal_mode_the_reshape() {
        let (mut store, augment, _dir) = fixtures();
        let rows = [
            (
                "",
                Depth::Reconstruct,
                Mode::Typing,
                "PCIe generation",
                false,
            ),
            (
                "<!-- reveal: line -->\n",
                Depth::Reconstruct,
                Mode::TypeLine,
                "PCIe generation",
                false,
            ),
            ("", Depth::Recall, Mode::Flip, "Bus generation: PCIe", true),
            (
                "<!-- reveal: line -->\n",
                Depth::Recall,
                Mode::LineByLine,
                "Bus generation: PCIe",
                true,
            ),
        ];
        for (directive, depth, expected_mode, expected_back, expected_reshaped) in rows {
            let mut cards = parse(&format!(
                "## What does the number after PCIe mean?\nPCIe generation\n{directive}"
            ));
            cards[0].display_back = Some(vec!["Bus generation: PCIe".into()]);
            seen(&mut store, &cards);
            let session = session_at(cards, &mut store, depth, NOW);

            let served = state(&session, &store, &augment, &Default::default(), Some(NOW));
            assert_eq!(expected_mode, served.mode, "{expected_mode:?}");
            let card = served.card.expect("a card is served");
            assert_eq!(
                [expected_back],
                card.back.as_slice(),
                "{expected_mode:?}: back"
            );
            assert_eq!(
                expected_reshaped, card.reshaped,
                "{expected_mode:?}: reshaped must describe what was actually served"
            );
            assert_eq!(
                1,
                card.answer_steps.len(),
                "{expected_mode:?}: one line, one step"
            );
        }
    }

    #[test]
    fn a_format_reshape_does_not_change_exact_authored_grading() {
        let (mut store, _augment, _dir) = fixtures();
        let mut cards = parse("## What does the number after PCIe mean?\nPCIe generation\n");
        cards[0].display_back = Some(vec!["Bus generation: PCIe".into()]);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &["PCIe generation".to_string()]).expect("feedback");
        assert!(
            feedback.passed,
            "the deck's authored answer must stay the exact target: {:?}",
            feedback.results
        );
    }

    #[test]
    fn a_reshaped_typeline_grades_the_authored_answer_it_is_served() {
        let (mut store, _augment, _dir) = fixtures();
        let mut cards = parse("## q\nA, B, C\n<!-- reveal: line -->\n");
        cards[0].display_back = Some(vec!["A".into(), "B".into(), "C".into()]);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &["A, B, C".to_string()]).expect("feedback");
        assert!(
            feedback.passed,
            "the deck's own words are the target: {:?}",
            feedback.results
        );

        let displayed = check_typed(
            &session,
            &["A".to_string(), "B".to_string(), "C".to_string()],
        )
        .expect("feedback");
        assert!(
            !displayed.passed,
            "the reshape's three display lines are not three fields to type: {:?}",
            displayed.results
        );
    }

    #[test]
    fn a_quote_marker_inside_a_fence_is_still_typed_content() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## q\n```text\n> not a quotation\n```\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);

        let feedback = check_typed(&session, &["```text".to_string()]).expect("feedback");
        assert_eq!(
            3,
            feedback.results.len(),
            "a fence's interior is source, so its `>` line is graded: {:?}",
            feedback.results
        );
    }

    #[test]
    fn check_typed_is_positional_for_typeline_and_in_place_blanks_only() {
        let rows = [
            ("typeline", "## q\none\ntwo\n<!-- reveal: line -->\n", false),
            ("several typed lines", "## q\none\ntwo\n", true),
            (
                "blanks typed in place",
                "## q\ntwo then one\n<!-- blank: span [g] hidden=\"one\" b:a1b2c3 -->\n<!-- blank: span [g] hidden=\"two\" b:d4e5f6 -->\n",
                false,
            ),
            (
                "blanks in a fence keep their own fields",
                "## q\n```text\ntwo then one\n```\n<!-- blank: span [g] hidden=\"one\" b:a1b2c3 -->\n<!-- blank: span [g] hidden=\"two\" b:d4e5f6 -->\n",
                true,
            ),
        ];
        let swapped = vec!["two".to_string(), "one".to_string()];
        for (label, deck, swap_passes) in rows {
            let (mut store, _augment, _dir) = fixtures();
            let cards = parse(deck);
            seen(&mut store, &cards);
            let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
            let feedback = check_typed(&session, &swapped).expect("feedback");
            assert_eq!(swap_passes, feedback.passed, "{label}: swapped lines");
            assert_eq!(2, feedback.results.len(), "{label}: results");
            if !swap_passes {
                let expected: Vec<&str> = feedback
                    .results
                    .iter()
                    .map(|r| r.expected.as_str())
                    .collect();
                assert_eq!(vec!["one", "two"], expected, "{label}: results by position");
            }
        }
    }

    #[test]
    fn typed_grading_accepts_plain_content_for_a_formatted_answer() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## capital\n**Paris**\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
        let feedback = check_typed(&session, &["Paris".to_string()]).expect("feedback");
        assert!(feedback.passed);
        assert_eq!("Paris", feedback.results[0].expected);
    }

    #[test]
    fn typed_grading_accepts_latex_source_without_math_delimiters() {
        let (mut store, _augment, _dir) = fixtures();
        let cards = parse("## square\n$x^2$\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
        let feedback = check_typed(&session, &["x^2".to_string()]).expect("feedback");
        assert!(feedback.passed);
        assert_eq!("x^2", feedback.results[0].expected);
    }

    #[test]
    fn blank_grading_uses_the_styled_spans_plain_content() {
        let (mut store, _augment, _dir) = fixtures();
        let cards =
            parse("## capital\n**Paris**\n<!-- blank: span hidden=\"Paris\" b:a1b2c3 -->\n");
        assert_eq!(["Paris"], cards[0].back.as_slice());
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
        let feedback = check_typed(&session, &["Paris".to_string()]).expect("feedback");
        assert!(feedback.passed);
        assert_eq!("Paris", feedback.results[0].expected);
    }

    #[test]
    fn keypoints_appear_only_for_an_explain_check_past_introduction() {
        let (mut store, mut augment, _dir) = fixtures();
        let mut cards = parse("## q\nfirst fact\nsecond fact\n");
        seen(&mut store, &cards);

        cards[0].display_back = Some(vec!["a reshaped".into(), "answer".into()]);
        let session = session_at(cards.clone(), &mut store, Depth::Reconstruct, NOW);
        let fallback = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(fallback.mode, Mode::Explain);
        assert_eq!(
            fallback.keypoints,
            Some(vec!["first fact".to_string(), "second fact".to_string()])
        );
        assert_eq!(fallback.keypoint_runs.as_ref().map(Vec::len), Some(2));

        augment.set_keypoints(
            &cards[0].id().unwrap(),
            vec!["one claim".to_string()],
            cards[0].content_fingerprint,
        );
        let cached = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(cached.keypoints, Some(vec!["one claim".to_string()]));
        assert_eq!(cached.keypoint_runs.as_ref().map(Vec::len), Some(1));

        let recall = session_at(cards.clone(), &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&recall, &store, &augment, &Default::default(), Some(NOW)).keypoints,
            None
        );

        let mut fresh = Store::open(_dir.path().join("fresh.json")).unwrap();
        let introduction = session_at(cards, &mut fresh, Depth::Reconstruct, NOW);
        let introduced = state(
            &introduction,
            &fresh,
            &augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(introduced.introducing);
        assert_eq!(introduced.keypoints, None);
    }

    #[test]
    fn explain_fallback_keypoints_exclude_supporting_quotations() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(
            "## q\nfirst claim\nsecond claim\n> supporting quotation\n> continued quotation\n",
        );
        seen(&mut store, &cards);

        let session = session_at(cards, &mut store, Depth::Reconstruct, NOW);
        let fallback = state(&session, &store, &augment, &Default::default(), Some(NOW));

        assert_eq!(fallback.mode, Mode::Explain);
        assert_eq!(
            fallback.keypoints,
            Some(vec!["first claim".to_string(), "second claim".to_string()]),
            "the checklist grades the answer's claims, not its supporting quotation"
        );
    }

    #[test]
    fn session_counters_mirror_the_session() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(FOUR);
        seen(&mut store, &cards);
        let mut session = session_at(cards, &mut store, Depth::Recall, NOW);
        let start = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(start.initial, 4);
        assert_eq!((start.reviews, start.passed, start.failed), (0, 0, 0));

        session.grade(&mut store, Grade::Pass, NOW);
        session.grade(&mut store, Grade::Fail, NOW);
        let later = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(later.reviews, 2);
        assert_eq!(later.passed, 1);
        assert_eq!(later.failed, 1);
    }

    #[test]
    fn an_introduction_only_sitting_reports_its_introduced_count() {
        let (_store, augment, _dir) = fixtures();
        let cards = parse(FOUR);
        let mut fresh = Store::open(_dir.path().join("fresh.json")).unwrap();
        let mut session = session_at(cards, &mut fresh, Depth::Recall, NOW);
        session.introduce_current(&mut fresh, NOW);
        session.introduce_current(&mut fresh, NOW);
        let s = state(&session, &fresh, &augment, &Default::default(), Some(NOW));
        assert_eq!(s.introduced, 2, "the summary must know new cards were met");
        assert_eq!((s.reviews, s.passed, s.failed), (0, 0, 0));
    }

    #[test]
    fn an_empty_finished_session_reports_the_soonest_next_due() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q1\na1\n## q2\na2\n");
        let sooner = cards[0].id().unwrap();
        let later = cards[1].id().unwrap();
        // Both cards met and still cooling: `sooner` comes due before `later`.
        store.get_or_insert(&sooner).introduced_ms = Some(NOW);
        store.get_or_insert(&later).introduced_ms = Some(NOW + 10_000);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert!(
            session.is_finished(),
            "every card is still inside its introduction cooldown"
        );
        let s = state(&session, &store, &augment, &Default::default(), Some(NOW));
        let cooldown = crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS;
        assert_eq!(
            s.next_due_ms,
            Some(NOW + cooldown),
            "the soonest due instant (the sooner card), not the latest"
        );
    }

    #[test]
    fn an_empty_finished_session_with_nothing_scheduled_has_no_next_due() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q1\na1\n");
        // No card has stored state and new intake is off, so the roster is
        // empty and there is nothing to be due.
        let session = Session::new(
            cards,
            &mut store,
            Box::new(Fsrs::default()),
            SessionOptions {
                new_cards_percent: 0,
                max_session: 0,
                ..Default::default()
            },
            NOW,
        );
        assert!(session.is_finished());
        let s = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(s.next_due_ms, None);
    }

    #[test]
    fn a_due_instant_equal_to_now_is_not_a_future_wakeup() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q1\na1\n");
        let id = cards[0].id().unwrap();
        store.get_or_insert(&id).introduced_ms = Some(T0);
        let now = T0 + crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS;
        let session = Session::new(
            cards,
            &mut store,
            Box::new(Fsrs::default()),
            SessionOptions {
                max_session: 0,
                new_cards_percent: 0,
                ..Default::default()
            },
            now,
        );
        assert!(session.is_finished());

        assert_eq!(
            None,
            state(&session, &store, &augment, &Default::default(), Some(now)).next_due_ms,
            "an opening at the present instant is due now, not a future countdown"
        );
    }

    #[test]
    fn an_active_session_carries_no_next_due() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(FOUR);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert!(!session.is_finished());
        let s = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert_eq!(s.next_due_ms, None, "only the finished payload carries it");
    }

    #[test]
    fn a_sitting_that_only_introduced_reports_when_those_cards_return() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(FOUR);
        let card_count = cards.len();
        let mut session = session_at(cards, &mut store, Depth::Recall, NOW);
        for index in 0..card_count {
            assert!(
                !session.is_finished(),
                "session finished after only {index} of {card_count} introductions"
            );
            session.introduce_current(&mut store, NOW);
        }
        assert!(
            session.is_finished(),
            "session did not finish after introducing all {card_count} cards once"
        );
        let s = state(&session, &store, &augment, &Default::default(), Some(NOW));

        assert!(s.introduced > 0, "the sitting introduced cards");
        assert_eq!(0, s.reviews, "and graded none");
        assert_eq!(
            Some(NOW + crate::scheduler::DEFAULT_INTRODUCTION_COOLDOWN_MS),
            s.next_due_ms,
            "the client cannot say when they come back without this"
        );
    }

    #[test]
    fn can_restart_flips_with_the_injected_clock() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q\na\n");
        seen(&mut store, &cards);
        let mut session = session_at(cards, &mut store, Depth::Recall, NOW);
        session.grade(&mut store, Grade::Pass, NOW);
        assert!(session.is_finished());

        let done = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert!(!done.can_restart, "nothing is due right after the pass");
        let much_later = NOW + 90 * 24 * 3_600_000;
        let again = state(
            &session,
            &store,
            &augment,
            &Default::default(),
            Some(much_later),
        );
        assert!(again.can_restart, "the card comes due again");
    }

    #[test]
    fn input_follows_the_card() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q\na\n<!-- input: draw -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).input,
            Input::Draw
        );
    }

    #[test]
    fn explicit_draw_input_reaches_a_math_span_review_card() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(
            "## q\n$\\gamma$\n<!-- input: draw -->\n<!-- blank: span hidden=\"\\\\gamma\" b:a1b2c3 -->\n",
        );
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).input,
            Input::Draw,
            "the authored span input must reach the review client"
        );
    }

    #[test]
    fn an_unpinned_math_span_draws_by_default() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse("## q\n$\\gamma$\n<!-- blank: span hidden=\"\\\\gamma\" b:a1b2c3 -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).input,
            Input::Draw,
            "the formula rule: a math span sketches unless pinned"
        );
    }

    #[test]
    fn a_block_input_pin_reaches_a_prose_span_card() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(
            "## q\nthe value is dropped\n<!-- input: draw -->\n<!-- blank: span hidden=\"dropped\" b:a1b2c3 -->\n",
        );
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).input,
            Input::Draw,
            "the block directive routes to the span card"
        );
    }

    #[test]
    fn a_span_cut_from_prose_is_typed_by_default() {
        let (mut store, augment, _dir) = fixtures();
        let cards =
            parse("## q\nthe value is dropped\n<!-- blank: span hidden=\"dropped\" b:a1b2c3 -->\n");
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recall, NOW);
        assert_eq!(
            state(&session, &store, &augment, &Default::default(), Some(NOW)).input,
            Input::Type
        );
    }

    /// The rule fills a gap and never overrules. A deck-level `input:` lands
    /// on the card before this point (deck.rs), so pinning it on the card
    /// covers both ways an author can say it.

    #[test]
    fn a_finished_session_reports_no_card_and_no_choices() {
        let (mut store, augment, _dir) = fixtures();
        let session = session_at(Vec::new(), &mut store, Depth::Recall, NOW);
        let state = state(&session, &store, &augment, &Default::default(), Some(NOW));
        assert!(state.finished);
        assert!(state.card.is_none());
        assert_eq!(state.choices, None);
        assert!(!state.introducing);
        assert_eq!(state.remaining, 0);
        assert_eq!(check_typed(&session, &["x".to_string()]), None);
        assert_eq!(choose(&session, &store, &augment, 0), None);
    }

    #[test]
    fn a_region_cards_view_classifies_asked_sibling_and_cover_masks() {
        let text = "## bones\n![](hand.png)\n                    <!-- blank: rect x=10 y=20 width=30 height=40 hidden=\"lunate\" b:a1b2c3 -->\n                    <!-- blank: rect x=50 y=60 width=30 height=40 hidden=\"hamate\" b:d4e5f6 -->\n                    <!-- cover: rect x=1 y=2 width=3 height=4 -->\n                    <!-- crop: rect x=0 y=0 width=90 height=90 -->\n<!-- id: card-bonesbonesbonesbonesbones -->\n";
        let cards = crate::parser::parse_str("t.md", text).unwrap();
        let lunate_card = cards
            .iter()
            .find(|card| card.back == vec!["lunate".to_string()])
            .expect("the first blank produced a card");
        let view = CardView::from(lunate_card);
        let image = &view.images[0];

        let roles: Vec<RegionRole> = image.regions.iter().map(|r| r.role).collect();
        assert_eq!(
            vec![RegionRole::Asked, RegionRole::Mask, RegionRole::Cover],
            roles,
            "own blank asked, the sibling's masked, the cover covered"
        );
        let reveals: Vec<bool> = image.regions.iter().map(|r| r.reveal_on_answer).collect();
        assert_eq!(
            vec![true, false, false],
            reveals,
            "on a region card only the asked blank reveals; the cover protects siblings"
        );
        assert_eq!(10.0, image.regions[0].x);
        assert_eq!(40.0, image.regions[0].height);
        assert_eq!("px", image.regions[0].unit);
        let crop = image.crop.as_ref().expect("the crop rides the view");
        assert_eq!(90.0, crop.width);

        assert!(
            cards.iter().all(|card| card.region.is_some()),
            "a blank-bearing block is a template: no plain card exists"
        );
        let hamate_card = cards
            .iter()
            .find(|card| card.back == vec!["hamate".to_string()])
            .expect("the second blank produced a card");
        let sibling_roles: Vec<RegionRole> = CardView::from(hamate_card).images[0]
            .regions
            .iter()
            .map(|r| r.role)
            .collect();
        assert_eq!(
            vec![RegionRole::Mask, RegionRole::Asked, RegionRole::Cover],
            sibling_roles,
            "each region card asks its own blank and masks the sibling's"
        );
    }

    fn masked_fence_deck() -> Vec<crate::card::Card> {
        let text = concat!(
            "## the request path\n",
            "```mermaid\n",
            "flowchart LR\n",
            "  Cache[store] --> B[Cache]\n",
            "```\n",
            "<!-- blank: span hidden=\"store\" -->\n",
            "<!-- blank: span hidden=\"Cache\" occurrence=2 -->\n",
        );
        crate::parser::parse_str("t.md", text).unwrap()
    }

    fn masked_fence_geometry(
        extra: Vec<crate::diagram::GeometryLabel>,
    ) -> crate::card::ResolvedDiagram {
        let interior = "flowchart LR\n  Cache[store] --> B[Cache]";
        let store = interior.find("store").unwrap() as u32;
        let cache = interior.rfind("Cache").unwrap() as u32;
        let label =
            |id: &str, text: &str, start: u32, end: u32, y: u32| crate::diagram::GeometryLabel {
                id: id.into(),
                text: text.into(),
                source: crate::diagram::LabelSource::Range { start, end },
                bounds: crate::diagram::PixelBox {
                    x: 10,
                    y,
                    width: 100,
                    height: 40,
                },
            };
        let mut labels = vec![
            label("Cache", "store", store, store + 5, 10),
            label("B", "Cache", cache, cache + 5, 50),
        ];
        labels.extend(extra);
        crate::card::ResolvedDiagram {
            fingerprint: crate::diagram::fingerprint(interior),
            png: std::path::PathBuf::from("/ws/assets/deck-x/asset-aa.png"),
            geometry: crate::diagram::DiagramGeometry {
                image: "asset-aa.png".to_string(),
                image_width: 376,
                image_height: 228,
                logical_width: 188,
                logical_height: 114,
                labels,
            },
        }
    }

    #[test]
    fn a_bound_span_projects_regions_and_a_leak_free_label_inventory() {
        let mut cards = masked_fence_deck();
        assert_eq!(2, cards.len(), "two blanks make two region cards");
        let card = cards
            .iter_mut()
            .find(|card| card.back == ["Cache"])
            .expect("the card asking the Cache label");
        card.resolved_diagrams = vec![masked_fence_geometry(Vec::new())];
        let view = CardView::from(&*card);
        let Some(
            [
                ContentUnit::Sentence { .. },
                ContentUnit::Diagram {
                    regions,
                    alt,
                    revealed_alt,
                    ..
                },
            ],
        ) = view.front_units.as_deref()
        else {
            panic!("the fence projects as a diagram: {:?}", view.front_units);
        };
        assert_eq!(2, regions.len(), "asked plus sibling: {regions:?}");
        let asked = regions
            .iter()
            .find(|region| region.role == RegionRole::Asked)
            .expect("the asked region");
        assert!(asked.reveal_on_answer, "the asked mask lifts on answer");
        assert_eq!(
            (50.0, 100.0),
            (asked.y, asked.width),
            "the asked box is the Cache label's raster box"
        );
        let sibling = regions
            .iter()
            .find(|region| region.role == RegionRole::Mask)
            .expect("the sibling region");
        assert!(!sibling.reveal_on_answer, "the sibling stays masked");
        assert_eq!(
            "diagram labels: …, …", alt,
            "pre-reveal accessible text names NO label"
        );
        assert!(
            !alt.contains("Cache"),
            "the id channel must not speak the answer"
        );
        assert_eq!(
            &Some("diagram labels: …, Cache".to_string()),
            revealed_alt,
            "post-reveal exposes only the asked label; the sibling stays masked"
        );
    }

    #[test]
    fn an_unbound_span_or_invalid_geometry_falls_back_to_masked_source() {
        // The span binds the stream's FIRST occurrence of `Cache`: the node
        // id, which is no label's source range.
        let text = concat!(
            "## q\n",
            "```mermaid\n",
            "flowchart LR\n",
            "  Cache[store] --> B[Cache]\n",
            "```\n",
            "<!-- blank: span hidden=\"Cache\" -->\n",
        );
        let mut cards = crate::parser::parse_str("t.md", text).unwrap();
        let card = &mut cards[0];
        card.resolved_diagrams = vec![masked_fence_geometry(Vec::new())];
        let view = CardView::from(&*card);
        let Some([ContentUnit::Sentence { .. }, ContentUnit::Code { lines }]) =
            view.front_units.as_deref()
        else {
            panic!(
                "an id-position span falls back to source: {:?}",
                view.front_units
            );
        };
        assert_eq!(
            vec![
                "flowchart LR".to_string(),
                "  ⍰[store] --> B[Cache]".to_string(),
            ],
            *lines,
            "the asked source span stays masked in the fallback"
        );

        // An UNRELATED label's hostile range fails the whole geometry before
        // anything slices, even though the asked span's own label is fine.
        let mut cards = masked_fence_deck();
        let card = cards
            .iter_mut()
            .find(|card| card.back == ["Cache"])
            .expect("the card asking the Cache label");
        card.resolved_diagrams = vec![masked_fence_geometry(vec![crate::diagram::GeometryLabel {
            id: "X".into(),
            text: "ghost".into(),
            source: crate::diagram::LabelSource::Range {
                start: 0,
                end: 9999,
            },
            bounds: crate::diagram::PixelBox {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
        }])];
        let view = CardView::from(&*card);
        let Some([ContentUnit::Sentence { .. }, ContentUnit::Code { lines }]) =
            view.front_units.as_deref()
        else {
            panic!(
                "an out-of-bounds unrelated range falls back to source: {:?}",
                view.front_units
            );
        };
        assert_eq!(
            vec![
                "flowchart LR".to_string(),
                "  Cache[⬚] --> B[⍰]".to_string(),
            ],
            *lines,
            "asked and sibling source spans stay masked in the fallback"
        );
    }

    #[test]
    fn a_plain_cards_cover_reveals_with_the_answer() {
        let text = "## marque\n![](car.png)\n<!-- cover: rect x=1 y=2 width=3 height=4 -->\n\n---\nBMW\n<!-- id: card-autosautosautosautosauto -->\n";
        let cards = crate::parser::parse_str("t.md", text).unwrap();
        let plain = &cards[0];
        assert!(
            plain.region.is_none(),
            "a cover-only block keeps its plain card"
        );
        let view = CardView::from(plain);
        let cover = &view.images[0].regions[0];
        assert_eq!(RegionRole::Cover, cover.role);
        assert!(
            cover.reveal_on_answer,
            "a plain card has no sibling questions to protect, so its cover reveals"
        );
    }

    #[test]
    fn a_blank_cards_cover_stays_masked_to_protect_its_sibling_question() {
        let text = "## diagram\n![](parts.png)\n<!-- cover: rect x=1 y=2 width=3 height=4 -->\nThe first is alpha; the second is beta.\n<!-- blank: span hidden=\"alpha\" b:a1b2c3 -->\n<!-- blank: span hidden=\"beta\" b:d4e5f6 -->\n";
        let cards = crate::parser::parse_str("t.md", text).unwrap();
        assert_eq!(2, cards.len(), "the block produces sibling span cards");

        for card in &cards {
            assert!(
                card.is_blank_card(),
                "this is a blank card, not a plain card"
            );
            let cover = &CardView::from(card).images[0].regions[0];
            assert_eq!(RegionRole::Cover, cover.role);
            assert!(
                !cover.reveal_on_answer,
                "answering one span must not uncover material that protects its sibling question"
            );
        }
    }

    const MULTI: &str =
        "---\nchoices: multiple\n---\n## evens\n- [x] 2\n- [x] 4\n- [ ] 3\n- [ ] 5\n";

    #[test]
    fn a_multiple_card_serves_its_full_option_set_and_flags_the_wire() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(MULTI);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let s = state(&session, &store, &augment, &Default::default(), Some(NOW));
        let options = s
            .choices
            .expect("an authored multiple card builds its pick");
        assert_eq!(
            4,
            options.len(),
            "both corrects and both distractors: {options:?}"
        );
        assert_eq!(Some(true), s.choices_multiple);
        assert_eq!(Mode::Choice, s.mode);
    }

    #[test]
    fn a_fresh_multiple_card_at_recall_is_introduced_by_its_pick_unless_skipped() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(MULTI);

        let introduction = session_at(cards.clone(), &mut store, Depth::Recall, NOW);
        let s = state(
            &introduction,
            &store,
            &augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(s.introducing, "precondition: the card is fresh");
        assert!(
            s.choices.is_some(),
            "the introduction of a select-all card is its own pick"
        );

        let skipping = Session::new(
            cards,
            &mut store,
            Box::new(Fsrs::default()),
            SessionOptions {
                depth: Depth::Recall,
                skip_introduction: true,
                ..Default::default()
            },
            NOW,
        );
        let s = state(&skipping, &store, &augment, &Default::default(), Some(NOW));
        assert!(!s.introducing);
        assert_eq!(
            s.choices, None,
            "skipping introduction: at Recall a select-all card is graded like any other"
        );
    }

    #[test]
    fn choose_multi_passes_only_the_exact_correct_set() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(MULTI);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        let q = current_question(&session, &store, &augment).expect("multi question");
        assert!(q.multiple);
        let correct = q.correct_set.clone();
        assert_eq!(2, correct.len());

        let exact = choose_multi(&session, &store, &augment, &correct).unwrap();
        assert!(exact.passed, "exact set passes");
        assert_eq!(correct, exact.correct);

        let mut noisy: Vec<usize> = correct.iter().rev().copied().collect();
        noisy.push(correct[0]);
        let normalized = choose_multi(&session, &store, &augment, &noisy).unwrap();
        assert!(
            normalized.passed,
            "order and duplicates normalize before grading"
        );
        assert_eq!(
            correct, normalized.chosen,
            "feedback echoes the normalized set"
        );

        assert!(
            !choose_multi(&session, &store, &augment, &correct[..1])
                .unwrap()
                .passed,
            "a subset fails"
        );
        let distractor = (0..q.options.len()).find(|i| !correct.contains(i)).unwrap();
        let mut superset = correct.clone();
        superset.push(distractor);
        assert!(
            !choose_multi(&session, &store, &augment, &superset)
                .unwrap()
                .passed,
            "a superset fails"
        );
        assert!(
            choose_multi(&session, &store, &augment, &[q.options.len()]).is_none(),
            "an out-of-range index is refused, not graded"
        );
    }

    #[test]
    fn single_and_multi_picks_refuse_each_others_questions() {
        let (mut store, augment, _dir) = fixtures();
        let cards = parse(MULTI);
        seen(&mut store, &cards);
        let session = session_at(cards, &mut store, Depth::Recognize, NOW);
        assert!(
            choose(&session, &store, &augment, 0).is_none(),
            "a single pick against a select-all question is refused"
        );

        let (mut store2, mut augment2, _dir2) = fixtures();
        let single = parse(FOUR);
        seen(&mut store2, &single);
        arm(&mut augment2, &single);
        let single_session = session_at(single, &mut store2, Depth::Recognize, NOW);
        assert!(
            choose_multi(&single_session, &store2, &augment2, &[0]).is_none(),
            "a multi pick against a single question is refused"
        );
    }

    #[test]
    fn a_distractorless_multiple_card_serves_no_pick() {
        let (store, augment, _dir) = fixtures();
        let mut fresh_store = Store::open(_dir.path().join("fresh.json")).unwrap();
        let cards = parse("---\nchoices: multiple\n---\n## all\n- [x] a\n- [x] b\n");
        let session = session_at(cards, &mut fresh_store, Depth::Recall, NOW);
        let s = state(
            &session,
            &fresh_store,
            &augment,
            &Default::default(),
            Some(NOW),
        );
        assert!(s.introducing);
        assert_eq!(None, s.choices, "nothing to choose against, so no pick");
        assert_eq!(None, s.choices_multiple);
        drop(store);
    }
}
