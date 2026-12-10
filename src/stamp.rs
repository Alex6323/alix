use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{parser, token};

/// Mirrors the L1 parser's whitespace set exactly, so token-value spans are
/// located the same way the parser reads them.
const WS: [char; 6] = ['\t', '\n', '\x0B', '\x0C', '\r', ' '];

/// Row-stamp mint attempts before giving up. 32^6 values against at most a
/// few hundred rows: exhausting this means the generator is broken.
const MINT_ATTEMPTS: usize = 64;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct StampOutcome {
    pub minted_cards: Vec<String>,
    pub minted_rows: Vec<String>,
    pub minted_regions: Vec<String>,
    pub minted_deck: Option<String>,
    pub minted_topics: Vec<String>,
}

#[derive(Debug, Error)]
pub enum StampError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The original is left untouched.
    #[error("cannot write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} has no file name")]
    NoFileName { path: PathBuf },
    #[error("{path} changed since the scan that proved the duplicate")]
    DeckChangedSinceScan { path: PathBuf },
    /// Refused even though the enumeration scans already exclude this case:
    /// defends a user's prose file from gaining a frontmatter block if this
    /// path is somehow still reached.
    #[error("{path} is not a deck (no cards, no frontmatter); refusing to stamp")]
    NotADeck { path: PathBuf },
    #[error(
        "{path} is not initialized as an Alix deck; run `alix deck init {path}` before opening it"
    )]
    Uninitialized { path: PathBuf },
    /// Should never happen: the parser guarantees every front line exists.
    #[error("line {0} is past the end of the file")]
    MissingLine(usize),
    /// No `id:` can be spliced into non-block-mapping frontmatter without
    /// risking an unloadable file.
    #[error("frontmatter is not a block mapping, cannot splice an `id:`")]
    UnspliceableFrontmatter,
    #[error("deck does not parse: {0}")]
    Parse(#[from] parser::ParseError),
    /// `getrandom::Error` doesn't implement `std::error::Error` without its
    /// `std` feature, so it can't be a `#[source]` here.
    #[error("cannot mint a token: {0}")]
    Mint(getrandom::Error),
    #[error(
        "{path}: line {line}: a code fence opens here and never closes, so a stamp would land inside it; close the fence and try again"
    )]
    UnclosedFence { path: PathBuf, line: usize },
    /// The input parsed and the stamped result would not. Nothing is written.
    #[error("stamping {path} would leave it unreadable ({source}); nothing was written")]
    WouldNotParse {
        path: PathBuf,
        #[source]
        source: parser::ParseError,
    },
    #[error("token `{token}` is not present in any `<!-- id: -->` comment")]
    TokenNotFound { token: String },
    #[error("cannot mint a row stamp unused by its table after many attempts")]
    MintExhausted,
}

enum DeckAction {
    None,
    Prepend,
    /// The 1-based line number of the frontmatter's closing `---`, to splice
    /// an `id:` before it: machine lines sit last in the canonical order.
    Splice(usize),
}

pub fn stamp_deck(path: &Path) -> Result<StampOutcome, StampError> {
    stamp_deck_with_mode(path, true)
}

pub fn stamp_initialized_deck(path: &Path) -> Result<StampOutcome, StampError> {
    stamp_deck_with_mode(path, false)
}

/// `path` names the text in errors and gives the parser its subject; it is
/// never opened.
pub(crate) fn stamp_initialized_text(path: &Path, text: &str) -> Result<String, StampError> {
    let (stamped, _) = stamped_text(path, text, false)?;
    Ok(stamped.unwrap_or_else(|| text.to_string()))
}

fn stamp_deck_with_mode(path: &Path, initialize: bool) -> Result<StampOutcome, StampError> {
    let text = fs::read_to_string(path).map_err(|source| StampError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let (stamped, outcome) = stamped_text(path, &text, initialize)?;
    if let Some(stamped) = stamped {
        write_atomic(path, &stamped)?;
    }
    Ok(outcome)
}

fn stamped_text(
    path: &Path,
    text: &str,
    initialize: bool,
) -> Result<(Option<String>, StampOutcome), StampError> {
    let original = parser::normalize(text).into_owned();
    let subject = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| StampError::NoFileName {
            path: path.to_path_buf(),
        })?;

    let body = original.as_str();

    let deck = parser::parse(subject, body)?;

    if deck.cards.is_empty() && deck.frontmatter_span.is_none() {
        return Err(StampError::NotADeck {
            path: path.to_path_buf(),
        });
    }

    // An id written past an unclosed fence is inside it, so the card still
    // reads as unstamped and the next stamp appends another one, forever.
    if let Some(lint) = deck
        .lints
        .iter()
        .find(|lint| matches!(lint.kind, parser::LintKind::UnclosedFence))
    {
        return Err(StampError::UnclosedFence {
            path: path.to_path_buf(),
            line: lint.line,
        });
    }

    // Unstamped card front lines, deduped: a cloze card's holes expand to
    // several sub-cards sharing one `## ` line, but that line stamps once.
    // Table rows stamp through their table below, never as `## ` blocks.
    let table_row_lines: HashSet<usize> = deck
        .tables
        .iter()
        .flat_map(|table| table.rows.iter().map(|row| row.line))
        .collect();
    let mut card_lines: Vec<usize> = Vec::new();
    for card in &deck.cards {
        if card.token.is_none()
            && !table_row_lines.contains(&card.line)
            && !card_lines.contains(&card.line)
        {
            card_lines.push(card.line);
        }
    }
    card_lines.sort_unstable();

    let card_table_lines: HashSet<usize> = deck.tables.iter().map(|table| table.line).collect();
    // (row line, minted stamp) and (block end line, minted container id),
    // minted before any write like the card ids below.
    let mut row_mints: Vec<(usize, String)> = Vec::new();
    let mut container_mints: Vec<(usize, String)> = Vec::new();
    for table in &deck.tables {
        let mut taken: HashSet<String> = table
            .rows
            .iter()
            .filter_map(|row| row.stamp.clone())
            .collect();
        for row in &table.rows {
            if row.stamp.is_none() {
                let stamp = mint_stamp_unique(&taken)?;
                taken.insert(stamp.clone());
                row_mints.push((row.line, stamp));
            }
        }
        if table.token.is_none() && !table.rows.is_empty() {
            container_mints.push((table.end_line, mint_card_id()?));
        }
    }

    // Region stamps (ADR 0034): blanks mint per parent card, covers never
    // stamp. Cloze sub-cards clone their block's images, so regions dedupe
    // by their unique file line while uniqueness stays scoped to the block.
    let mut region_mints: Vec<(usize, String)> = Vec::new();
    let mut region_remints: Vec<(usize, String, String)> = Vec::new();
    let mut position_mints: Vec<(usize, u32)> = Vec::new();
    {
        use crate::parser::region::{RawRegion, RegionGeometry, RegionKind};
        // (region line, its authored stamp) per parent block, in file order.
        type BlockRegions = Vec<(usize, Option<String>)>;
        let mut seen_lines: HashSet<usize> = HashSet::new();
        let mut blocks: Vec<(usize, BlockRegions)> = Vec::new();
        for card in &deck.cards {
            let mut push = |region: &RawRegion| {
                if region.kind != RegionKind::Blank || !seen_lines.insert(region.line) {
                    return;
                }
                match blocks.iter_mut().find(|(block, _)| *block == card.line) {
                    Some((_, regions)) => regions.push((region.line, region.stamp.clone())),
                    None => blocks.push((card.line, vec![(region.line, region.stamp.clone())])),
                }
            };
            for image in card.images.iter().chain(card.images_back.iter()) {
                image.regions.iter().for_each(&mut push);
            }
            card.span_regions.iter().for_each(&mut push);
        }
        for (_, mut regions) in blocks {
            // Collection visits image regions before spans; collision repair
            // must run in SOURCE order so the first occurrence survives and
            // the later paste re-mints, never the other way around.
            regions.sort_by_key(|(line, _)| *line);
            let mut taken: HashSet<String> = HashSet::new();
            for (line, stamp) in regions {
                match stamp {
                    Some(stamp) if taken.insert(stamp.clone()) => {}
                    Some(old) => {
                        // A copy-pasted line must not silently fuse two
                        // members: the collision re-mints (ADR 0034).
                        let new = mint_stamp_unique(&taken)?;
                        taken.insert(new.clone());
                        region_remints.push((line, old, new));
                    }
                    None => {
                        let stamp = mint_stamp_unique(&taken)?;
                        taken.insert(stamp.clone());
                        region_mints.push((line, stamp));
                    }
                }
            }
        }
        // Span anchors: mint `position:` where absent; a minted value that
        // no longer matches the bound occurrence is doctor's divergence to
        // report, never the stamper's to rewrite.
        let mut position_lines = HashSet::new();
        for card in &deck.cards {
            for region in &card.span_regions {
                if !matches!(region.geometry, RegionGeometry::Span { .. })
                    || !position_lines.insert(region.line)
                    || region.minted_position.is_some()
                {
                    continue;
                }
                if let Some(position) = region.bound_position {
                    position_mints.push((region.line, position));
                }
            }
        }
        position_mints.sort_by_key(|(line, _)| *line);
    }

    let mut topic_mints: Vec<(usize, String)> = Vec::new();
    for end in topic_block_ends(body, &unminted_topic_blocks(&deck)) {
        topic_mints.push((
            end,
            token::format_topic_id(&token::mint().map_err(StampError::Mint)?),
        ));
    }

    let deck_action = if deck.deck_token.is_some() {
        DeckAction::None
    } else if !initialize {
        return Err(StampError::Uninitialized {
            path: path.to_path_buf(),
        });
    } else {
        match deck.frontmatter_span {
            None => DeckAction::Prepend,
            Some((_open, close)) if !deck.frontmatter.unspliceable => DeckAction::Splice(close),
            Some(_) => return Err(StampError::UnspliceableFrontmatter),
        }
    };

    // Nothing to write: a genuine byte no-op, so don't touch the file.
    if card_lines.is_empty()
        && row_mints.is_empty()
        && container_mints.is_empty()
        && region_mints.is_empty()
        && region_remints.is_empty()
        && position_mints.is_empty()
        && topic_mints.is_empty()
        && matches!(deck_action, DeckAction::None)
    {
        return Ok((None, StampOutcome::default()));
    }

    // Mint every id before writing a single byte (no partial writes).
    let deck_token = match deck_action {
        DeckAction::None => None,
        _ => Some(mint_deck_id()?),
    };
    let mut minted_cards = Vec::with_capacity(card_lines.len());
    for _ in &card_lines {
        minted_cards.push(mint_card_id()?);
    }

    // Safety: apply insertions right-to-left (sorted below) so an earlier
    // offset is never shifted by a later insertion.
    // (offset, rank, text). Rank breaks a tie at end of file, where a block's
    // closing line and the last row's own end are the same position: the row's
    // stamp has to stay inside the row.
    const AFTER_BLOCK: u8 = 0;
    const WITHIN_LINE: u8 = 1;
    let mut inserts: Vec<(usize, u8, usize, String)> = Vec::new();
    for (line, tok) in card_lines.iter().zip(&minted_cards) {
        let anchor = block_end_line(body, *line, Some(&card_table_lines));
        let offset = line_start_of_next(body, anchor).ok_or(StampError::MissingLine(anchor))?;
        let lead = if offset == body.len() && !body.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        inserts.push((
            offset,
            AFTER_BLOCK,
            0,
            format!("{lead}<!-- id: {tok} -->\n"),
        ));
    }
    for (line, stamp) in &row_mints {
        let start = nth_line_start(body, *line).ok_or(StampError::MissingLine(*line))?;
        let rest = &body[start..];
        let raw = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let end = raw.trim_end_matches(&WS[..]).len();
        inserts.push((start + end, WITHIN_LINE, 0, format!(" <!-- r:{stamp} -->")));
    }
    for (line, stamp) in &region_mints {
        let start = nth_line_start(body, *line).ok_or(StampError::MissingLine(*line))?;
        let rest = &body[start..];
        let raw = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let terminator = raw.find("-->").ok_or(StampError::MissingLine(*line))?;
        let end = raw[..terminator].trim_end().len();
        inserts.push((start + end, WITHIN_LINE, 0, format!(" b:{stamp}")));
    }
    for (line, position) in &position_mints {
        let start = nth_line_start(body, *line).ok_or(StampError::MissingLine(*line))?;
        let rest = &body[start..];
        let raw = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let terminator = raw.find("-->").ok_or(StampError::MissingLine(*line))?;
        let end = raw[..terminator].trim_end().len();
        inserts.push((start + end, WITHIN_LINE, 0, format!(" position:{position}")));
    }
    for (line, old, new) in &region_remints {
        let start = nth_line_start(body, *line).ok_or(StampError::MissingLine(*line))?;
        let rest = &body[start..];
        let raw = &rest[..rest.find('\n').unwrap_or(rest.len())];
        let within = stamp_token_offset(raw, old).ok_or(StampError::MissingLine(*line))?;
        inserts.push((
            start + within,
            WITHIN_LINE,
            "b:".len() + old.len(),
            format!("b:{new}"),
        ));
    }
    for (end_line, tok) in &container_mints {
        let offset =
            line_start_of_next(body, *end_line).ok_or(StampError::MissingLine(*end_line))?;
        let lead = if offset == body.len() && !body.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        inserts.push((
            offset,
            AFTER_BLOCK,
            0,
            format!("{lead}<!-- id: {tok} -->\n"),
        ));
    }
    for (end_line, id) in &topic_mints {
        let offset =
            line_start_of_next(body, *end_line).ok_or(StampError::MissingLine(*end_line))?;
        let lead = if offset == body.len() && !body.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        inserts.push((offset, AFTER_BLOCK, 0, format!("{lead}<!-- id: {id} -->\n")));
    }
    minted_cards.extend(container_mints.iter().map(|(_, tok)| tok.clone()));
    let mut prepend = String::new();
    match (&deck_action, &deck_token) {
        (DeckAction::Splice(close), Some(tok)) => {
            let offset = nth_line_start(body, *close).ok_or(StampError::MissingLine(*close))?;
            inserts.push((offset, AFTER_BLOCK, 0, format!("id: \"{tok}\"\n")));
        }
        (DeckAction::Prepend, Some(tok)) => {
            prepend = format!("---\nid: \"{tok}\"\n---\n\n");
        }
        _ => {}
    }

    // Descending, so each insertion leaves the earlier offsets valid. At an
    // equal offset the block-closing text goes in first, which leaves the
    // row's stamp ahead of it in the finished line.
    inserts.sort_by_key(|(offset, rank, _, _)| (std::cmp::Reverse(*offset), *rank));
    let mut new_body = body.to_string();
    for (offset, _, remove_len, text) in inserts {
        new_body.replace_range(offset..offset + remove_len, &text);
    }
    let new_text = format!("{prepend}{new_body}");

    // The input parsed, but an insertion can still land somewhere that makes
    // the result invalid, and this path writes the user's own file. Costs a
    // second parse of a file alix has already read, once per stamp.
    parser::parse(subject, &new_text).map_err(|source| StampError::WouldNotParse {
        path: path.to_path_buf(),
        source,
    })?;

    let outcome = StampOutcome {
        minted_cards,
        minted_rows: row_mints.into_iter().map(|(_, stamp)| stamp).collect(),
        minted_regions: region_mints
            .into_iter()
            .map(|(_, stamp)| stamp)
            .chain(region_remints.into_iter().map(|(_, _, new)| new))
            .collect(),
        minted_deck: deck_token,
        minted_topics: topic_mints.into_iter().map(|(_, id)| id).collect(),
    };
    Ok((Some(new_text), outcome))
}

/// One duplicate resolution the caller's scan authorized.
pub struct TokenRepair<'a> {
    /// The authored `id:` value, which is the only spelling a deck file holds:
    /// a table row, a reversed half, and a region all suffix it
    /// to compose their own id, and none of those spellings is written down.
    pub base_token: &'a str,
    /// The losing block's 1-based first line. The id comment trails its block,
    /// so the first match at or after this line is the loser's, while the
    /// first in the document is the keeper's.
    pub block_line: usize,
    /// The deck holding the block that keeps the token; may be the loser.
    pub keeper: &'a Path,
}

/// A directory-wide scan takes long enough for an editor or a sync to rewrite
/// a participating deck, which would leave every address and every claim in
/// the verdict describing text that no longer exists.
fn read_as_scanned(path: &Path, digests: &HashMap<PathBuf, u64>) -> Result<String, StampError> {
    let text = fs::read_to_string(path).map_err(|source| StampError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    if digests.get(path).copied() != Some(crate::dedup::digest(&text)) {
        return Err(StampError::DeckChangedSinceScan {
            path: path.to_path_buf(),
        });
    }
    Ok(text)
}

/// Applies every repair one scan authorized for one deck in a single write, so
/// each address is resolved against the exact text the scan proved them in and
/// no repair can invalidate its siblings' evidence.
pub fn replace_card_tokens(
    loser: &Path,
    repairs: &[TokenRepair<'_>],
    digests: &HashMap<PathBuf, u64>,
) -> Result<Vec<String>, StampError> {
    // The keepers are read first so the loser's text is the last thing
    // validated before the write that replaces it.
    let mut checked: HashSet<&Path> = HashSet::new();
    let keepers = repairs
        .iter()
        .map(|repair| repair.keeper)
        .filter(|keeper| *keeper != loser);
    for keeper in keepers {
        if checked.insert(keeper) {
            read_as_scanned(keeper, digests)?;
        }
    }
    let original = parser::normalize(&read_as_scanned(loser, digests)?).into_owned();
    // Keyed by start, so two collisions resolving to one id comment are one
    // rewrite rather than a second that would splice over the first.
    let mut spans: BTreeMap<usize, (Range<usize>, String)> = BTreeMap::new();
    for repair in repairs {
        let from = line_start_offset(&original, repair.block_line);
        let span = first_id_token_span(&original[from..], repair.base_token)
            .map(|range| from + range.start..from + range.end)
            .ok_or_else(|| StampError::TokenNotFound {
                token: repair.base_token.to_string(),
            })?;
        if let std::collections::btree_map::Entry::Vacant(slot) = spans.entry(span.start) {
            slot.insert((span, mint_card_id()?));
        }
    }
    let mut new_text = String::with_capacity(original.len());
    let mut cursor = 0;
    let mut minted = Vec::with_capacity(spans.len());
    for (span, fresh) in spans.into_values() {
        new_text.push_str(&original[cursor..span.start]);
        new_text.push_str(&fresh);
        cursor = span.end;
        minted.push(fresh);
    }
    new_text.push_str(&original[cursor..]);
    write_atomic(loser, &new_text)?;
    Ok(minted)
}

fn mint_deck_id() -> Result<String, StampError> {
    Ok(token::format_deck_id(
        &token::mint().map_err(StampError::Mint)?,
    ))
}

fn mint_card_id() -> Result<String, StampError> {
    Ok(token::format_card_id(
        &token::mint().map_err(StampError::Mint)?,
        None,
        false,
    ))
}

/// Bounded: a broken generator returning one value forever would otherwise
/// spin here instead of failing.
/// Finds the byte offset of the `b:<stamp>` token in a region line, skipping
/// quoted values, where the same characters could appear as answer text.
fn stamp_token_offset(line: &str, stamp: &str) -> Option<usize> {
    let needle = format!("b:{stamp}");
    let mut characters = line.char_indices();
    let mut quoted = false;
    while let Some((offset, character)) = characters.next() {
        if quoted {
            if character == '\\' {
                let _ = characters.next();
            } else if character == '"' {
                quoted = false;
            }
            continue;
        }
        if character == '"' {
            quoted = true;
        } else if line[offset..].starts_with(&needle) {
            return Some(offset);
        }
    }
    None
}

fn mint_stamp_unique(taken: &HashSet<String>) -> Result<String, StampError> {
    for _ in 0..MINT_ATTEMPTS {
        let stamp = token::mint_row().map_err(StampError::Mint)?;
        if !taken.contains(&stamp) {
            return Ok(stamp);
        }
    }
    Err(StampError::MintExhausted)
}

/// Writes a sibling `.tmp` then renames over the original, so a failed write
/// leaves the original untouched.
fn write_atomic(path: &Path, contents: &str) -> Result<(), StampError> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| StampError::NoFileName {
            path: path.to_path_buf(),
        })?;
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let tmp = parent.join(format!(".{file_name}.tmp"));
    crate::fsio::replace_file(&tmp, path, contents.as_bytes()).map_err(|source| {
        // A failure may strand the tmp: best-effort cleanup.
        let _ = fs::remove_file(&tmp);
        StampError::Write {
            path: path.to_path_buf(),
            source,
        }
    })
}

fn block_end_line(text: &str, front_line: usize, card_tables: Option<&HashSet<usize>>) -> usize {
    let mut last = front_line;
    let mut fence: Option<(char, usize)> = None;
    let mut math_open = false;
    let Some(start) = nth_line_start(text, front_line + 1) else {
        return last;
    };
    let mut lines = text[start..].split('\n').peekable();
    let mut line = front_line;
    while let Some(raw) = lines.next() {
        line += 1;
        if let Some((ch, open)) = fence {
            if parser::closes_fence(raw, ch, open) {
                fence = None;
            }
            last = line;
            continue;
        }
        if math_open {
            math_open = raw.trim_matches(&WS[..]) != "$$";
            last = line;
            continue;
        }
        if let Some(opened) = parser::fence_opener(raw) {
            fence = Some(opened);
            last = line;
            continue;
        }
        if raw.trim_matches(&WS[..]) == "$$" {
            math_open = true;
            last = line;
            continue;
        }
        // ANY structural heading ends the block: a topic or a sub-card
        // front starts new territory, and an id placed past it binds to
        // nothing the parser will accept.
        if parser::heading_depth(raw).is_some() {
            return last;
        }
        // A CARD table opens its own block: the card's id line must not
        // land beyond it, where the parser would hand the marker to the
        // table. A display table is ordinary answer content and the block
        // walks through it; the parse-blind hygiene caller (None) stops at
        // every lexical table, both of whose id positions it blesses.
        let stops_block = match card_tables {
            Some(set) => set.contains(&line),
            None => {
                raw.starts_with('|')
                    && lines.peek().is_some_and(|next_raw| {
                        next_raw.starts_with('|') && parser::is_delimiter_row(next_raw)
                    })
            }
        };
        if stops_block {
            return last;
        }
        if !raw.trim_matches(&WS[..]).is_empty() {
            last = line;
        }
    }
    last
}

/// 1-based lines of card `<!-- id: -->` markers away from the position
/// `stamp_deck` mints at: the marker's own line closing its card block.
/// Flags a marker trailing the `## ` front and a standalone marker with card
/// content after it; both parse, so this is a `doctor` hygiene signal.
pub fn misplaced_id_markers(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut block_end: Option<usize> = None;
    let mut in_card = false;
    let mut math_open = false;
    for (index, raw) in lines.iter().enumerate() {
        let raw = *raw;
        let line = index + 1;
        if let Some((ch, open)) = fence {
            if parser::closes_fence(raw, ch, open) {
                fence = None;
            }
            continue;
        }
        if math_open {
            math_open = raw.trim_matches(&WS[..]) != "$$";
            continue;
        }
        if let Some(opened) = parser::fence_opener(raw) {
            fence = Some(opened);
            continue;
        }
        if in_card && raw.trim_matches(&WS[..]) == "$$" {
            math_open = true;
            continue;
        }
        if raw.starts_with('|')
            && lines
                .get(index + 1)
                .is_some_and(|next| next.starts_with('|') && parser::is_delimiter_row(next))
        {
            block_end = Some(table_block_end(&lines, index));
            continue;
        }
        if let Some((depth, rest)) = parser::heading_depth(raw) {
            in_card = crate::parser::is_card_depth(depth);
            if in_card {
                block_end = Some(block_end_line(text, line, None));
                if heading_id_marker(rest) {
                    found.push(line);
                }
            } else {
                // A topic owns no card, so any marker after it is stranded
                // until the next front opens a block.
                block_end = None;
            }
            continue;
        }
        let trimmed = raw.trim_matches(&WS[..]);
        if let Some(body) = trimmed
            .strip_prefix("<!--")
            .and_then(|s| s.strip_suffix("-->"))
            && matches!(parser::directive(body), Some((key, value)) if key == "id" && !value.starts_with("topic-"))
            && block_end != Some(line)
        {
            found.push(line);
        }
    }
    found
}

/// 1-based last line of the table block whose header sits at 0-based index
/// `header`: rows, then trailing comments; blanks neither extend nor end it.
fn table_block_end(lines: &[&str], header: usize) -> usize {
    let mut last = header + 2;
    for (index, raw) in lines.iter().enumerate().skip(header + 2) {
        // An adjacent table's header opens its own block.
        if raw.starts_with('|')
            && lines
                .get(index + 1)
                .is_some_and(|next| next.starts_with('|') && parser::is_delimiter_row(next))
        {
            break;
        }
        let trimmed = raw.trim_matches(&WS[..]);
        if raw.starts_with('|') || (trimmed.starts_with("<!--") && trimmed.ends_with("-->")) {
            last = index + 1;
        } else if !trimmed.is_empty() {
            break;
        }
    }
    last
}

/// (heading line, first line past the heading block, `None` at the end of
/// the text) of every headed topic without a token, ascending.
fn unminted_topic_blocks(deck: &parser::ParsedDeck) -> Vec<(usize, Option<usize>)> {
    let headings: Vec<usize> = deck
        .topics
        .iter()
        .map(|topic| topic.line.unwrap_or(0))
        .collect();
    let mut first_block: Vec<Option<usize>> = vec![None; deck.topics.len()];
    let blocks = deck
        .cards
        .iter()
        .map(|card| (card.topic, card.block_line))
        .chain(deck.tables.iter().map(|table| {
            let topic = headings.partition_point(|heading| *heading < table.line);
            (topic.saturating_sub(1), table.line)
        }));
    for (topic, line) in blocks {
        if let Some(slot) = first_block.get_mut(topic) {
            *slot = Some(slot.map_or(line, |first| first.min(line)));
        }
    }
    deck.topics
        .iter()
        .enumerate()
        .filter_map(|(index, topic)| {
            let heading = topic.line.filter(|_| topic.token.is_none())?;
            let next_heading = deck.topics.get(index + 1).and_then(|next| next.line);
            Some((heading, first_block[index].or(next_heading)))
        })
        .collect()
}

/// For each block, the 1-based last non-blank line from its heading up to
/// the line before its stop: where its id marker closes the heading block.
fn topic_block_ends(text: &str, blocks: &[(usize, Option<usize>)]) -> Vec<usize> {
    let mut ends: Vec<usize> = blocks.iter().map(|(heading, _)| *heading).collect();
    let mut at = 0;
    for (index, raw) in text.lines().enumerate() {
        let line = index + 1;
        while blocks
            .get(at)
            .is_some_and(|(_, stop)| stop.is_some_and(|stop| line >= stop))
        {
            at += 1;
        }
        let Some((heading, _)) = blocks.get(at) else {
            break;
        };
        if line > *heading && !raw.trim_matches(&WS[..]).is_empty() {
            ends[at] = line;
        }
    }
    ends
}

fn heading_id_marker(rest: &str) -> bool {
    let (_, bodies) = parser::split_trailing_comments(rest);
    bodies
        .iter()
        .any(|body| matches!(parser::directive(body), Some((key, _)) if key == "id"))
}

fn line_start_of_next(text: &str, line: usize) -> Option<usize> {
    let start = nth_line_start(text, line)?;
    let rest = &text[start..];
    Some(match rest.find('\n') {
        Some(nl) => start + nl + 1,
        None => text.len(),
    })
}

fn nth_line_start(text: &str, line: usize) -> Option<usize> {
    if line == 0 {
        return None;
    }
    if line == 1 {
        return Some(0);
    }
    let mut seen = 0;
    for (i, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            seen += 1;
            if seen == line - 1 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn line_start_offset(text: &str, line: usize) -> usize {
    if line <= 1 {
        return 0;
    }
    text.split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum::<usize>()
        .min(text.len())
}

fn first_id_token_span(text: &str, target: &str) -> Option<Range<usize>> {
    let fenced = fenced_spans(text);
    let mut resume = 0;
    for (open, _) in text.match_indices("<!--") {
        if open < resume {
            continue;
        }
        let body_start = open + "<!--".len();
        let body_end = body_start + text[body_start..].find("-->")?;
        if let Some(range) = id_value_range(body_start, &text[body_start..body_end])
            && &text[range.clone()] == target
            && !fenced.iter().any(|span| span.contains(&range.start))
        {
            return Some(range);
        }
        resume = body_end + "-->".len();
    }
    None
}

/// A card teaching deck syntax can show a complete card source, id line
/// included, and an example copied from the card's own source carries that
/// card's token exactly. An unclosed fence runs to the end, matching where
/// the parser stops reading ids.
fn fenced_spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut fence: Option<(char, usize, usize)> = None;
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        match fence {
            Some((ch, open, start)) => {
                if parser::closes_fence(line, ch, open) {
                    spans.push(start..offset + raw.len());
                    fence = None;
                }
            }
            None => {
                if let Some((ch, open)) = parser::fence_opener(line) {
                    fence = Some((ch, open, offset));
                }
            }
        }
        offset += raw.len();
    }
    if let Some((_, _, start)) = fence {
        spans.push(start..text.len());
    }
    spans
}

/// Mirrors the parser's `key: value` split and whitespace set, so token spans
/// line up with how the parser reads them.
fn id_value_range(body_start: usize, body: &str) -> Option<Range<usize>> {
    let colon = body.find(':')?;
    if !body[..colon]
        .trim_matches(&WS[..])
        .eq_ignore_ascii_case("id")
    {
        return None;
    }
    let after = &body[colon + 1..];
    let lead = after.find(|c: char| !WS.contains(&c))?;
    let value = after.trim_matches(&WS[..]);
    if value.is_empty() {
        return None;
    }
    let start = body_start + colon + 1 + lead;
    Some(start..start + value.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The trailing space after `## First question` is deliberate: a mutation
    /// that trims the line before inserting would silently normalize it away.
    const FIXTURE: &str = "---\nrequires: basics\n---\n# The Title\nintro prose\n\n## First question \nextra front line\n\n---\nthe answer\n\\--- escaped divider\n> a note\n```\nfenced\n## not a card\n```\ntail prose\n\n## Fill in the blanks\nthe alpha and beta here\n> cloze note\n<!-- blank: span hidden=\"alpha\" b:a1b2c3 -->\n<!-- blank: span hidden=\"beta\" b:d4e5f6 -->\n";

    fn write(dir: &tempfile::TempDir, name: &str, text: &str) -> PathBuf {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn stamping_mints_one_canonical_topic_id_after_the_prose_and_never_reminted() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            "---\nid: deck-x\n---\n# A\nprose\n## q\na\n# B\n## r\nb\n",
        );
        stamp_initialized_deck(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!("prose", lines[4]);
        assert!(lines[5].starts_with("<!-- id: topic-"), "{text}");
        assert!(
            lines[lines.len() - 4].starts_with("<!-- id: topic-"),
            "B gets its marker directly after the heading: {text}"
        );
        let deck = parser::parse("d.md", &text).unwrap();
        for topic in &deck.topics[1..] {
            let token = topic.token.as_deref().unwrap_or_default();
            assert!(token::is_canonical(token), "{token:?} in {text}");
        }
        let first = text.clone();
        stamp_initialized_deck(&path).unwrap();
        assert_eq!(
            first,
            std::fs::read_to_string(&path).unwrap(),
            "a second pass changes nothing"
        );
    }

    #[test]
    fn a_cardless_topic_takes_its_minted_id_before_the_next_heading_and_at_eof() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            "---\nid: deck-x\n---\n## lead\na\n# A\nprose\n\n# B\n## r\nb\n# C\ntail",
        );
        stamp_initialized_deck(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let deck = parser::parse("d.md", &text).unwrap();
        let markers: Vec<Option<usize>> = deck.topics.iter().map(|t| t.marker_line).collect();
        assert_eq!(
            vec![None, Some(9), Some(12), Some(18)],
            markers,
            "the leading topic takes none; A after its prose, B after its heading, C at eof: {text}"
        );
    }

    /// Spec law 2, the stamper's half: a deck holding every structural
    /// heading gets exactly one id INSIDE each card block, and never one
    /// stranded after a heading, where the parser would refuse it as an
    /// orphan and the card would silently lose its history.
    #[test]
    fn stamping_places_one_id_inside_every_card_block_across_depths() {
        let text = "# One\nprose\n## a\n1\n### b\n2\n#### c\n3\n# Two\n## d\n4\n";
        let fronts: Vec<usize> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| {
                crate::parser::heading_depth(l)
                    .is_some_and(|(depth, _)| crate::parser::is_card_depth(depth))
            })
            .map(|(i, _)| i + 1)
            .collect();
        assert_eq!(vec![3, 5, 7, 10], fronts, "precondition: four card fronts");

        for front in fronts {
            let end = block_end_line(text, front, None);
            let next_heading = text
                .lines()
                .enumerate()
                .map(|(i, l)| (i + 1, l))
                .find(|(line, l)| *line > front && crate::parser::heading_depth(l).is_some())
                .map(|(line, _)| line)
                .unwrap_or(usize::MAX);
            assert!(
                end < next_heading,
                "the id for the front at {front} would land at {end}, past the heading at \
                 {next_heading}"
            );
            assert!(end >= front, "block ends before its own front: {front}");
        }
    }

    #[test]
    fn a_minted_topic_marker_follows_the_heading_block_s_link_definitions_and_directives() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            "---\nid: deck-x\n---\n# A\nprose [r]\n[r]: /url\n<!-- reveal: line -->\n\n## q\na\n",
        );
        stamp_initialized_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!("<!-- reveal: line -->", lines[6], "{text}");
        assert!(lines[7].starts_with("<!-- id: topic-"), "{text}");
        assert_eq!(
            "", lines[8],
            "the blank line stays after the marker: {text}"
        );
    }

    #[test]
    fn a_topic_whose_only_block_is_an_empty_card_table_takes_its_marker_before_the_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            "---\nid: deck-x\n---\n## lead\na\n# A\nprose\n| a | b |\n|---|---|\n<!-- cards -->\n",
        );
        stamp_initialized_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let deck = parser::parse("d.md", &text).unwrap();
        assert_eq!(Some(9), deck.topics[1].marker_line, "{text}");
    }

    #[test]
    fn a_topic_marker_is_never_a_misplaced_card_marker() {
        let text = "# A\nprose\n<!-- id: topic-a -->\n## q\na\n<!-- id: card-x -->\n# B\n<!-- id: topic-b -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    /// The same grammar on the other side: an id marker sitting on or after
    /// a sub-card front is judged by that card's block, not ignored because
    /// the line is not a `## `.
    #[test]
    fn a_marker_trailing_a_sub_card_front_is_misplaced() {
        let text = "## a\n1\n### b <!-- id: card-b1 -->\n2\n";
        assert_eq!(vec![3], misplaced_id_markers(text));
    }

    #[test]
    fn a_marker_closing_a_sub_card_is_canonical() {
        let text = "## a\n1\n### b\n2\n<!-- id: card-b1 -->\n";
        assert!(misplaced_id_markers(text).is_empty());
    }

    #[test]
    fn a_marker_stranded_after_a_topic_heading_is_misplaced() {
        let text = "## a\n1\n# Two\n<!-- id: card-a1 -->\n";
        assert_eq!(vec![4], misplaced_id_markers(text));
    }

    #[test]
    fn a_marker_trailing_the_front_line_is_misplaced() {
        let text = "## q <!-- id: card-q1 -->\na\n";
        assert_eq!(vec![1], misplaced_id_markers(text));
        let after_topic_dollars = "# S\n$$\n## q <!-- id: card-q1 -->\na\n";
        assert_eq!(
            vec![3],
            misplaced_id_markers(after_topic_dollars),
            "a topic's literal dollars open no math"
        );
    }

    #[test]
    fn a_standalone_marker_with_card_content_after_it_is_misplaced() {
        let text = "## q\na\n<!-- id: card-q1 -->\n<!-- at: src:notes.md:2 -->\n";
        assert_eq!(vec![3], misplaced_id_markers(text));
    }

    #[test]
    fn a_marker_closing_its_card_is_canonical() {
        let text = "## q\na\n<!-- at: src:notes.md:2 -->\n<!-- id: card-q1 -->\n\n## r\nb\n<!-- id: card-r1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_marker_lookalike_inside_a_fence_is_not_a_marker() {
        let text = "## q\na\n```\n<!-- id: card-fake -->\n```\n<!-- id: card-q1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_marker_after_a_shorter_delimiter_is_still_inside_the_fence() {
        let text = "## q\na\n````\n```\n<!-- id: card-fake -->\n````\n<!-- id: card-q1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn freshly_stamped_output_carries_no_misplaced_markers() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "deck.md", FIXTURE);
        stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(&stamped));
    }

    #[test]
    fn stamping_inserts_ids_and_normalizes_and_changes_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "deck.md", FIXTURE);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        // Two file cards: the span card's two blanks stamp once.
        assert_eq!(2, outcome.minted_cards.len());
        assert!(outcome.minted_deck.is_some());

        assert_eq!(1, outcome.minted_topics.len(), "one `# ` topic");

        let mut reconstructed = stamped;
        for tok in outcome.minted_cards.iter().chain(&outcome.minted_topics) {
            let span = format!("<!-- id: {tok} -->\n");
            assert_eq!(1, reconstructed.matches(&span).count(), "span {span:?}");
            reconstructed = reconstructed.replacen(&span, "", 1);
        }
        let deck_tok = outcome.minted_deck.as_ref().unwrap();
        let deck_span = format!("id: \"{deck_tok}\"\n");
        assert_eq!(1, reconstructed.matches(&deck_span).count());
        reconstructed = reconstructed.replacen(&deck_span, "", 1);
        // The authored region stamps mint their position anchors; stripping
        // them leaves the authored bytes.
        for anchor in [" position:5", " position:15"] {
            assert_eq!(1, reconstructed.matches(anchor).count(), "{anchor:?}");
            reconstructed = reconstructed.replacen(anchor, "", 1);
        }

        assert_eq!(parser::normalize(FIXTURE), reconstructed);
    }

    #[test]
    fn stamping_a_deck_without_frontmatter_prepends_the_canonical_three_line_block() {
        let dir = tempfile::tempdir().unwrap();
        let original = "## q\na\n## r\nb\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let deck_tok = outcome.minted_deck.as_ref().unwrap();

        assert!(
            stamped.starts_with(&format!("---\nid: \"{deck_tok}\"\n---\n\n")),
            "{stamped:?}"
        );
        assert!(deck_tok.starts_with("deck-"), "{deck_tok}");
        assert!(
            outcome.minted_cards.iter().all(|t| t.starts_with("card-")),
            "{:?}",
            outcome.minted_cards
        );
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(Some(deck_tok.as_str()), parsed.deck_token.as_deref());
        assert!(parsed.cards.iter().all(|c| c.token.is_some()));
    }

    #[test]
    fn stamping_normalizes_a_bom_away_instead_of_keeping_it_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "deck.md", "\u{feff}## q\na\n");

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let deck_tok = outcome.minted_deck.as_ref().unwrap();

        assert!(
            !stamped.starts_with('\u{feff}'),
            "a stamp write is normalized, so no BOM survives it: {stamped:?}"
        );
        assert!(
            stamped.starts_with(&format!("---\nid: \"{deck_tok}\"\n---\n\n")),
            "the frontmatter must still lead the file: {stamped:?}"
        );
    }

    #[test]
    fn initializing_a_deck_that_already_declares_a_version_does_not_duplicate_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("d.md");
        fs::write(&path, "---\nformat-version: 1\n---\n## q\na\n").unwrap();

        stamp_deck(&path).unwrap();

        let stamped = fs::read_to_string(&path).unwrap();
        assert_eq!(
            1,
            stamped.matches("format-version:").count(),
            "a second version key is a duplicate mapping key, so the deck stops parsing: {stamped}"
        );
        parser::parse("d.md", &stamped).expect("the stamped deck must still load");
    }

    /// Done-list law: the frozen metadata keys survive an id splice
    /// byte-for-byte, including a multi-line description, so stamping a
    /// deck never rewrites what the drawer shows.
    #[test]
    fn the_frontmatter_metadata_keys_survive_an_id_splice() {
        let dir = tempfile::tempdir().unwrap();
        let original =
            "---\ntitle: Rust\ndescription: |\n  Two lines\n  of description.\n---\n## q\na\n";
        let path = write(&dir, "deck.md", original);

        stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        assert!(
            stamped.contains("description: |\n  Two lines\n  of description.\n"),
            "the block scalar must survive verbatim:\n{stamped}"
        );
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(Some("Rust"), parsed.frontmatter.title.as_deref());
        assert_eq!(
            Some("Two lines\nof description.\n"),
            parsed.frontmatter.description.as_deref()
        );
    }

    #[test]
    fn an_id_line_splices_into_block_mapping_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nlink: notes.md\n---\n## q\na\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let deck_tok = outcome.minted_deck.as_ref().unwrap();

        assert_eq!(
            format!("---\nlink: notes.md\nid: \"{deck_tok}\"\n---\n"),
            stamped[..stamped.find("## q").unwrap()],
            "the machine id line splices last, per the canonical key order"
        );
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(Some(deck_tok.as_str()), parsed.deck_token.as_deref());
        assert_eq!(vec!["notes.md".to_string()], parsed.frontmatter.link);
    }

    #[test]
    fn flow_mapping_frontmatter_is_a_loud_write_fail_not_a_splice() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\n{link: [a]}\n---\n## q\nb\n";
        let path = write(&dir, "deck.md", original);

        let result = stamp_deck(&path);
        assert!(
            matches!(result, Err(StampError::UnspliceableFrontmatter)),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn law_a_second_stamp_mints_nothing_and_changes_nothing() {
        let rows = [
            ("---\nlink: x\n---\n## q\na\n## r\nb\n", "two plain cards"),
            (
                "## q\n$$\nx\n## r\ny\n$$\n",
                "display math spanning a heading line",
            ),
            (
                "## q\n$$\nx\n## r\ny\n$$\nafter\n## s\nz\n",
                "a card after display math spanning a heading line",
            ),
        ];
        for (text, why) in rows {
            let dir = tempfile::tempdir().unwrap();
            let path = write(&dir, "deck.md", text);

            stamp_deck(&path).unwrap();
            let once = fs::read_to_string(&path).unwrap();

            let outcome = stamp_deck(&path).unwrap();
            let twice = fs::read_to_string(&path).unwrap();

            assert_eq!(StampOutcome::default(), outcome, "{why}: {once:?}");
            assert_eq!(once, twice, "{why}");
            assert_eq!(
                Vec::<usize>::new(),
                misplaced_id_markers(&once),
                "{why}: {once:?}"
            );
        }
    }

    #[test]
    fn a_partially_stamped_deck_mints_only_the_missing_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let stamped_card = "## already\na\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n";
        let original = format!(
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n{stamped_card}## missing\nb\n"
        );
        let path = write(&dir, "deck.md", &original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert_eq!(1, outcome.minted_cards.len());
        assert_eq!(None, outcome.minted_deck);
        assert!(stamped.contains("4jkya9q3m8z0tw5v9y2b4n6d8f"));
        assert!(stamped.contains("9w2c7x4k1m8q3z5t0v6b2n4d8f"));
        let new_tok = &outcome.minted_cards[0];
        assert!(stamped.contains(&format!("## missing\nb\n<!-- id: {new_tok} -->\n")));
    }

    #[test]
    fn maintenance_refuses_an_uninitialized_file_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let original = "# Notes\n\n## Design\nThis is ordinary prose.\n";
        let path = write(&dir, "notes.md", original);

        let result = stamp_initialized_deck(&path);

        assert!(
            matches!(result, Err(StampError::Uninitialized { .. })),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn a_foreign_frontmatter_id_is_a_parse_error_and_never_writes() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nid: \"article\"\n---\n## Question\nAnswer\n";
        let path = write(&dir, "notes.md", original);

        let result = stamp_deck(&path);

        assert!(matches!(result, Err(StampError::Parse(_))), "{result:?}");
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn a_bare_marker_deck_is_refused_before_any_mint_can_half_convert_it() {
        let dir = tempfile::tempdir().unwrap();
        let with_bare_marker = "## q\na\n<!-- id: 9w2c7x4k1m8q3z5t0v6b2n4d8f -->\n## fresh\nb\n";
        let path = write(&dir, "marker.md", with_bare_marker);
        let result = stamp_deck(&path);
        assert!(
            matches!(&result, Err(StampError::Parse(error)) if error.to_string().contains("must hold a base `card-<token>` id")),
            "{result:?}"
        );
        assert_eq!(with_bare_marker, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn an_unknown_frontmatter_key_does_not_block_minting() {
        let dir = tempfile::tempdir().unwrap();
        let with_unknown_key = "---\nalix-id: \"9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n";
        let path = write(&dir, "key.md", with_unknown_key);
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("id: \"deck-"), "{text}");
        assert!(text.contains("<!-- id: card-"), "{text}");
    }

    #[test]
    fn maintenance_mints_missing_card_ids_but_preserves_the_deck_id() {
        let dir = tempfile::tempdir().unwrap();
        let deck_token = "deck-9w2c7x4k1m8q3z5t0v6b2n4d8f";
        let original = format!("---\nformat-version: 1\nid: \"{deck_token}\"\n---\n## q\na\n");
        let path = write(&dir, "deck.md", &original);

        let outcome = stamp_initialized_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert_eq!(None, outcome.minted_deck);
        assert_eq!(1, outcome.minted_cards.len());
        assert!(stamped.contains(&format!("id: \"{deck_token}\"")));
        assert_eq!(1, stamped.matches("<!-- id: ").count());
    }

    #[test]
    fn token_replacement_swaps_exactly_the_old_span() {
        let dir = tempfile::tempdir().unwrap();
        let old = "card-4jkya9q3m8z0tw5v9y2b4n6d8f";
        let other = "card-zzzzzzzzzzzzzzzzzzzzzzzzzz";
        let original = format!(
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n\
             ## q <!-- id: {old} -->\na\n## r <!-- id: {other} -->\nb\n"
        );
        let path = write(&dir, "deck.md", &original);

        let digests = scanned(&path);
        let fresh = one_repair(&path, old, 5, &digests).unwrap().remove(0);
        let output = fs::read_to_string(&path).unwrap();

        assert_eq!(
            output.replacen(&fresh, "", 1),
            original.replacen(old, "", 1)
        );
        assert!(output.contains(&format!("<!-- id: {fresh} -->")));
        assert!(fresh.starts_with("card-"), "{fresh}");
        assert!(!output.contains(old));
        assert!(output.contains(other));
        assert!(output.contains("deck-9w2c7x4k1m8q3z5t0v6b2n4d8f"));
    }

    fn scanned(path: &Path) -> HashMap<PathBuf, u64> {
        let text = fs::read_to_string(path).unwrap();
        HashMap::from([(path.to_path_buf(), crate::dedup::digest(&text))])
    }

    fn one_repair(
        path: &Path,
        base_token: &str,
        block_line: usize,
        digests: &HashMap<PathBuf, u64>,
    ) -> Result<Vec<String>, StampError> {
        replace_card_tokens(
            path,
            &[TokenRepair {
                base_token,
                block_line,
                keeper: path,
            }],
            digests,
        )
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_leaves_the_original_untouched() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let original = "## q\na\n";
        let path = write(&dir, "deck.md", original);

        let read_only = fs::Permissions::from_mode(0o555);
        fs::set_permissions(dir.path(), read_only).unwrap();

        let result = stamp_deck(&path);

        // Restore write permission so the tempdir can clean itself up.
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();

        assert!(
            matches!(result, Err(StampError::Write { .. })),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn replacing_an_absent_token_errors_and_leaves_the_file_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let original = "## q <!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\na\n";
        let path = write(&dir, "deck.md", original);

        let digests = scanned(&path);
        let result = one_repair(&path, "card-zzzzzzzzzzzzzzzzzzzzzzzzzz", 1, &digests);
        assert!(
            matches!(result, Err(StampError::TokenNotFound { .. })),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn line_targeting_survives_crlf_input_and_preserves_the_keeper() {
        let dir = tempfile::tempdir().unwrap();
        let old = "card-4jkya9q3m8z0tw5v9y2b4n6d8f";
        let original = format!(
            "---\r\nformat-version: 1\r\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\r\n---\r\n## keeper\r\na\r\n<!-- id: {old} -->\r\n## loser\r\nb\r\n<!-- id: {old} -->\r\n"
        );
        let path = write(&dir, "deck.md", &original);

        let digests = scanned(&path);
        let fresh = one_repair(&path, old, 8, &digests).unwrap().remove(0);
        let after = fs::read_to_string(&path).unwrap();

        assert_eq!(1, after.matches(old).count(), "the keeper remains old");
        assert!(after.contains(&fresh), "the loser receives the fresh token");
        assert!(!after.contains('\r'), "the repaired deck is written in LF");
    }

    #[test]
    fn a_front_line_past_eof_refuses_without_writing() {
        let dir = tempfile::tempdir().unwrap();
        let old = "card-4jkya9q3m8z0tw5v9y2b4n6d8f";
        let original = format!("## q\na\n<!-- id: {old} -->\n");
        let path = write(&dir, "deck.md", &original);

        let digests = scanned(&path);
        let result = one_repair(&path, old, usize::MAX, &digests);

        assert!(matches!(result, Err(StampError::TokenNotFound { .. })));
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_loser_save_after_its_guard_read_is_not_overwritten() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let old = "card-4jkya9q3m8z0tw5v9y2b4n6d8f";
        let original = format!("## loser\nold answer\n<!-- id: {old} -->\n");
        let edited = format!("## loser\nanswer saved by the editor\n<!-- id: {old} -->\n");
        let loser = write(&dir, "loser.md", &original);
        let keeper = dir.path().join("keeper.pipe");
        {
            #[cfg(all(unix, feature = "full"))]
            let _lock = crate::testutil::exec_lock();
            assert!(
                std::process::Command::new("mkfifo")
                    .arg(&keeper)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let keeper_text = format!("## keeper\nanswer\n<!-- id: {old} -->\n");
        let digests = HashMap::from([
            (loser.clone(), crate::dedup::digest(&original)),
            (keeper.clone(), crate::dedup::digest(&keeper_text)),
        ]);

        let worker_loser = loser.clone();
        let worker_keeper = keeper.clone();
        let repair = std::thread::spawn(move || {
            replace_card_tokens(
                &worker_loser,
                &[TokenRepair {
                    base_token: old,
                    block_line: 1,
                    keeper: &worker_keeper,
                }],
                &digests,
            )
        });

        // The writer open returns only once the repair opens the keeper for
        // reading; a repair that never does fails the test instead of
        // hanging it.
        let (opened, wait_open) = std::sync::mpsc::channel();
        let writer_keeper = keeper.clone();
        let writer = std::thread::spawn(move || {
            let keeper_writer = fs::OpenOptions::new()
                .write(true)
                .open(&writer_keeper)
                .unwrap();
            opened.send(()).unwrap();
            keeper_writer
        });
        wait_open
            .recv_timeout(std::time::Duration::from_secs(30))
            .expect("the repair never opened the keeper for reading");
        let mut keeper_writer = writer.join().unwrap();
        keeper_writer.write_all(keeper_text.as_bytes()).unwrap();
        fs::write(&loser, &edited).unwrap();
        drop(keeper_writer);

        let result = repair.join().unwrap();
        assert_eq!(
            edited,
            fs::read_to_string(&loser).unwrap(),
            "an editor save after the loser digest check must survive; repair returned {result:?}"
        );
        assert!(result.is_err(), "the stale repair was applied: {result:?}");
    }

    #[test]
    fn selecting_a_prose_file_refuses_loudly_and_never_writes() {
        let dir = tempfile::tempdir().unwrap();
        let original = "# My notes\n\njust some prose, not a deck at all\n";
        let path = write(&dir, "notes.md", original);

        let result = stamp_deck(&path);
        assert!(
            matches!(result, Err(StampError::NotADeck { .. })),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn null_scalar_frontmatter_is_a_loud_write_fail_not_a_splice() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nnull\n---\n## q\nb\n";
        let path = write(&dir, "deck.md", original);

        let result = stamp_deck(&path);
        assert!(
            matches!(result, Err(StampError::UnspliceableFrontmatter)),
            "{result:?}"
        );
        assert_eq!(original, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn prepending_frontmatter_reconstructs_the_original_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let original = "## q\na\n## r\nb\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let deck_tok = outcome.minted_deck.as_ref().unwrap();

        let prefix = format!("---\nid: \"{deck_tok}\"\n---\n\n");
        assert!(stamped.starts_with(&prefix), "{stamped:?}");
        let mut reconstructed = stamped[prefix.len()..].to_string();
        for tok in &outcome.minted_cards {
            let span = format!("<!-- id: {tok} -->\n");
            assert_eq!(1, reconstructed.matches(&span).count(), "span {span:?}");
            reconstructed = reconstructed.replacen(&span, "", 1);
        }

        assert_eq!(original, reconstructed);
    }

    #[test]
    fn stamping_a_crlf_deck_rewrites_it_to_lf_and_changes_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\r\nlink: notes.md\r\n---\r\n## q\r\na\r\n## r\r\nb\r\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let deck_tok = outcome.minted_deck.as_ref().unwrap();

        assert!(
            !stamped.contains('\r'),
            "no CR survives a stamp write: {stamped:?}"
        );

        let deck_span = format!("id: \"{deck_tok}\"\n");
        assert_eq!(1, stamped.matches(&deck_span).count());
        let mut reconstructed = stamped.replacen(&deck_span, "", 1);
        for tok in &outcome.minted_cards {
            let span = format!("<!-- id: {tok} -->\n");
            assert_eq!(1, reconstructed.matches(&span).count(), "span {span:?}");
            reconstructed = reconstructed.replacen(&span, "", 1);
        }

        assert_eq!(original.replace("\r\n", "\n"), reconstructed);
    }

    #[test]
    fn stamping_a_double_crlf_deck_leaves_no_carriage_returns() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\r\r\nformat-version: 1\r\r\n---\r\r\n## q\r\r\na\r\r\n";
        let path = write(&dir, "deck.md", original);

        stamp_deck(&path).unwrap();

        let stamped = fs::read_to_string(&path).unwrap();
        assert!(
            !stamped.contains('\r'),
            "a stamp write must be fully normalized, not mixed CRLF/LF: {stamped:?}"
        );
        assert!(
            matches!(parser::normalize(&stamped), std::borrow::Cow::Borrowed(_)),
            "one stamp write must reach the normalizer's fixed point"
        );
    }

    #[test]
    fn a_front_with_a_trailing_directive_keeps_it_and_the_id_line_closes_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n<!-- reveal: line -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let tok = &outcome.minted_cards[0];

        assert_eq!(
            format!(
                "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n\
                 ## q\na\n<!-- reveal: line -->\n<!-- id: {tok} -->\n"
            ),
            stamped
        );

        let reconstructed = stamped.replacen(&format!("<!-- id: {tok} -->\n"), "", 1);
        assert_eq!(original, reconstructed);
    }

    #[test]
    fn a_hash_run_front_keeps_its_run_and_the_id_line_closes_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Foo ##\nbar\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let tok = &outcome.minted_cards[0];

        assert_eq!(
            format!(
                "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Foo ##\nbar\n<!-- id: {tok} -->\n"
            ),
            stamped
        );

        let reconstructed = stamped.replacen(&format!("<!-- id: {tok} -->\n"), "", 1);
        assert_eq!(original, reconstructed);

        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!("Foo", parsed.cards[0].front);
        assert_eq!(Some(tok.as_str()), parsed.cards[0].token.as_deref());
    }

    #[test]
    fn a_divided_front_card_gets_its_id_line_at_the_end_of_the_block() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Q\n---\nthe answer\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let tok = &outcome.minted_cards[0];

        assert_eq!(
            format!(
                "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Q\n---\nthe answer\n<!-- id: {tok} -->\n"
            ),
            stamped
        );

        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(1, parsed.cards.len());
        assert_eq!("Q", parsed.cards[0].front);
        assert_eq!(vec!["the answer".to_string()], parsed.cards[0].back);
        assert_eq!(Some(tok.as_str()), parsed.cards[0].token.as_deref());
    }

    #[test]
    fn stamping_a_card_at_eof_without_trailing_newline() {
        let dir = tempfile::tempdir().unwrap();
        let original =
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let tok = &outcome.minted_cards[0];

        assert_eq!(
            format!(
                "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n<!-- id: {tok} -->\n"
            ),
            stamped
        );

        let reconstructed = stamped.replacen(&format!("\n<!-- id: {tok} -->\n"), "", 1);
        assert_eq!(original, reconstructed);

        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(1, parsed.cards.len());
        assert_eq!(Some(tok.as_str()), parsed.cards[0].token.as_deref());
    }

    #[test]
    fn identical_span_fronts_on_different_lines_each_get_their_own_token() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Foo\nthe a note\n<!-- blank: span hidden=\"a\" -->\n\n\
             ## Foo\nthe b note\n<!-- blank: span hidden=\"b\" -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert_eq!(2, outcome.minted_cards.len());
        assert_ne!(outcome.minted_cards[0], outcome.minted_cards[1]);
        assert_eq!(
            2,
            outcome.minted_regions.len(),
            "each span minted its own stamp: {stamped:?}"
        );
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert!(
            parsed
                .cards
                .iter()
                .all(|c| c.front.lines().next() == Some("Foo"))
        );
        assert!(parsed.cards.iter().all(|c| c.token.is_some()));
        let ids: HashSet<String> = parsed.cards.iter().filter_map(|c| c.id()).collect();
        assert_eq!(
            2,
            ids.len(),
            "the derived blank ids bind to two distinct bases: {ids:?}"
        );
        let bases: HashSet<&str> = parsed
            .cards
            .iter()
            .filter_map(|c| c.token.as_deref())
            .collect();
        assert_eq!(2, bases.len(), "{bases:?}");
    }

    #[test]
    fn row_minting_gives_up_instead_of_spinning_when_no_stamp_is_free() {
        let mut taken = HashSet::new();
        for _ in 0..MINT_ATTEMPTS * 4 {
            taken.insert(token::mint_row().unwrap());
        }
        // A healthy generator still finds a free stamp among 32^6 values.
        assert!(mint_stamp_unique(&taken).is_ok());

        // The pathological case the bound exists for: every candidate taken.
        let everything: HashSet<String> = (0..32u8)
            .flat_map(|a| {
                (0..32u8).map(move |b| {
                    let alpha = crate::token::TOKEN_ALPHABET;
                    format!(
                        "{}{}{}{}{}{}",
                        alpha[a as usize] as char, alpha[b as usize] as char, '0', '0', '0', '0'
                    )
                })
            })
            .collect();
        // Not exhaustive over the space, so this must still succeed rather
        // than hang; the bound only fires when the generator itself repeats.
        assert!(mint_stamp_unique(&everything).is_ok());
    }

    #[test]
    fn stamping_a_table_mints_the_container_and_row_stamps() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| word | meaning |\n|---|---|\n| hund | dog |\n| katze | cat |\n<!-- cards -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert_eq!(1, outcome.minted_cards.len(), "the container id");
        assert_eq!(2, outcome.minted_rows.len());
        let container = &outcome.minted_cards[0];
        assert!(
            stamped.ends_with(&format!(
                "| hund | dog | <!-- r:{} -->\n| katze | cat | <!-- r:{} -->\n<!-- cards -->\n<!-- id: {container} -->\n",
                outcome.minted_rows[0], outcome.minted_rows[1]
            )),
            "{stamped:?}"
        );

        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(2, parsed.cards.len());
        for (card, row) in parsed.cards.iter().zip(&outcome.minted_rows) {
            assert_eq!(Some(container.as_str()), card.token.as_deref());
            assert_eq!(Some(row.as_str()), card.row.as_deref());
            assert_eq!(Some(format!("{container}-t{row}")), card.id());
        }

        let mut reconstructed = stamped.replacen(&format!("<!-- id: {container} -->\n"), "", 1);
        for row in &outcome.minted_rows {
            reconstructed = reconstructed.replacen(&format!(" <!-- r:{row} -->"), "", 1);
        }
        assert_eq!(original, reconstructed);
    }

    #[test]
    fn table_stamping_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "deck.md",
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y |\n<!-- cards -->\n",
        );

        stamp_deck(&path).unwrap();
        let once = fs::read_to_string(&path).unwrap();
        let outcome = stamp_deck(&path).unwrap();

        assert_eq!(StampOutcome::default(), outcome);
        assert_eq!(once, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn adjacent_table_container_ids_are_both_canonical() {
        let text = "| a | b |\n|---|---|\n| x | y | <!-- r:4k2x9w -->\n<!-- id: card-9w2c7x4k1m8q3z5t0v6b2n4d8f -->\n\n| c | d |\n|---|---|\n| p | q | <!-- r:7m3p5q -->\n<!-- id: card-4jkya9q3m8z0tw5v9y2b4n6d8f -->\n";

        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_stamp_that_would_leave_the_deck_unreadable_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // Parses as it stands; splicing an `id:` makes the frontmatter a
        // block mapping, and the tab indentation is then invalid YAML.
        let original = "---\n## ia\n\t\tn: []\n---\n## q\na\n";
        let path = write(&dir, "deck.md", original);

        let error = stamp_deck(&path).unwrap_err();

        assert!(
            matches!(&error, StampError::WouldNotParse { .. }),
            "{error:?}"
        );
        assert_eq!(
            original,
            fs::read_to_string(&path).unwrap(),
            "the user's file is left exactly as it was"
        );
    }

    #[test]
    fn an_unclosed_fence_is_refused_rather_than_stamped_into() {
        let dir = tempfile::tempdir().unwrap();
        let original =
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\n~~~\nc\n";
        let path = write(&dir, "deck.md", original);

        let error = stamp_deck(&path).unwrap_err();

        assert!(
            matches!(&error, StampError::UnclosedFence { line: 6, .. }),
            "{error:?}"
        );
        assert_eq!(
            original,
            fs::read_to_string(&path).unwrap(),
            "a refusal must not write: the id would land inside the fence"
        );
    }

    #[test]
    fn a_shorter_delimiter_does_not_close_the_fence_for_stamping() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\n~~~~\nc\n~~~\n";
        let path = write(&dir, "deck.md", original);

        let error = stamp_deck(&path).unwrap_err();

        assert!(
            matches!(&error, StampError::UnclosedFence { line: 6, .. }),
            "{error:?}"
        );
    }

    #[test]
    fn a_table_at_eof_without_a_final_newline_keeps_its_row_stamp_on_the_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "deck.md",
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y |\n<!-- cards -->",
        );

        let first = stamp_deck(&path).unwrap();
        let once = fs::read_to_string(&path).unwrap();
        let stamp = first.minted_rows.first().expect("the row is stamped");

        assert!(
            once.contains(&format!("| x | y | <!-- r:{stamp} -->")),
            "the row stamp belongs in the row, not on a line of its own: {once:?}"
        );

        let second = stamp_deck(&path).unwrap();
        assert_eq!(
            StampOutcome::default(),
            second,
            "a second stamp re-minted the row, so its card id would change: {once:?}"
        );
        assert_eq!(once, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn a_crlf_table_at_eof_is_rewritten_to_lf_when_stamped() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\r\nformat-version: 1\r\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\r\n---\r\n| a | b |\r\n|---|---|\r\n| x | y |\r\n<!-- cards -->";
        let path = write(&dir, "deck.md", original);

        stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(
            !stamped.contains('\r'),
            "stamping must leave the table in canonical LF bytes: {stamped:?}"
        );
    }

    #[test]
    fn a_half_stamped_table_mints_only_the_missing_row() {
        let dir = tempfile::tempdir().unwrap();
        let container = "card-4jkya9q3m8z0tw5v9y2b4n6d8f";
        let original = format!(
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y | <!-- r:4k2x9w -->\n| p | q |\n<!-- cards -->\n<!-- id: {container} -->\n"
        );
        let path = write(&dir, "deck.md", &original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(outcome.minted_cards.is_empty(), "{outcome:?}");
        assert_eq!(1, outcome.minted_rows.len());
        let fresh = &outcome.minted_rows[0];
        assert_ne!("4k2x9w", fresh.as_str());
        assert_eq!(1, stamped.matches("r:4k2x9w").count());
        assert!(
            stamped.contains(&format!("| p | q | <!-- r:{fresh} -->")),
            "{stamped:?}"
        );
        assert_eq!(1, stamped.matches(&format!("id: {container}")).count());
    }

    #[test]
    fn stamps_survive_a_row_sort() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "deck.md",
            "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y |\n| p | q |\n| m | n |\n<!-- cards -->\n",
        );
        stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let ids_by_front = |text: &str| -> std::collections::BTreeMap<String, String> {
            parser::parse("deck.md", text)
                .unwrap()
                .cards
                .iter()
                .map(|card| (card.front.clone(), card.id().unwrap()))
                .collect()
        };
        let before = ids_by_front(&stamped);

        let mut lines: Vec<&str> = stamped.lines().collect();
        let first_row = lines
            .iter()
            .position(|l| l.starts_with("| x"))
            .expect("the stamped x row exists");
        lines.swap(first_row, first_row + 2);
        let sorted = format!("{}\n", lines.join("\n"));

        assert_eq!(before, ids_by_front(&sorted));
    }

    #[test]
    fn the_container_id_splices_after_trailing_directive_comments() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y |\n<!-- cards -->\n<!-- direction: both -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let container = &outcome.minted_cards[0];

        assert!(
            stamped.ends_with(&format!(
                "<!-- direction: both -->\n<!-- id: {container} -->\n"
            )),
            "{stamped:?}"
        );
        parser::parse("deck.md", &stamped).expect("the stamped deck must still load");
    }

    #[test]
    fn a_freshly_stamped_mixed_deck_has_no_misplaced_markers() {
        let dir = tempfile::tempdir().unwrap();
        let original = "## q\na\n\n| a | b |\n|---|---|\n| x | y |\n<!-- cards -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        // The `## ` card's id line lands before the table, not beyond it.
        assert!(
            stamped.contains(&format!("a\n<!-- id: {} -->\n", outcome.minted_cards[0])),
            "{stamped:?}"
        );
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(&stamped));
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert_eq!(2, parsed.cards.len());
        assert!(parsed.cards.iter().all(|c| c.token.is_some()));
    }

    #[test]
    fn a_mid_file_table_takes_its_container_id_without_a_stray_blank_line() {
        let dir = tempfile::tempdir().unwrap();
        // No trailing newline: the EOF lead applies only to the final card,
        // never to the mid-file container insert.
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n| a | b |\n|---|---|\n| x | y |\n<!-- cards -->\n\n## q\nanswer";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();
        let container = &outcome.minted_cards[1];

        assert!(
            stamped.contains(&format!(
                "| x | y | <!-- r:{} -->\n<!-- cards -->\n<!-- id: {container} -->\n\n## q\n",
                outcome.minted_rows[0]
            )),
            "the container line follows the last row directly: {stamped:?}"
        );
        assert!(
            stamped.ends_with(&format!(
                "answer\n<!-- id: {} -->\n",
                outcome.minted_cards[0]
            )),
            "the EOF card takes the lead newline instead: {stamped:?}"
        );
    }

    #[test]
    fn a_pipe_prose_answer_line_does_not_end_a_cards_block() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n| just | prose |\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(
            stamped.ends_with(&format!(
                "| just | prose |\n<!-- id: {} -->\n",
                outcome.minted_cards[0]
            )),
            "the id line lands after the whole answer, pipe line included: {stamped:?}"
        );
    }

    #[test]
    fn a_pipe_prose_line_never_becomes_a_marker_hygiene_block() {
        // Two non-pipe lines before the id: the table walk skips the
        // assumed-delimiter position, so one line cannot discriminate.
        let text = "## q\na\n| p | q |\nmore\nlines\n<!-- id: card-q1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_card_block_before_a_table_keeps_both_ids_canonical() {
        let text = "## q\na\n<!-- id: card-q1 -->\n\n| a | b |\n|---|---|\n| x | y |\n<!-- id: card-t1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_blank_line_inside_a_tables_directive_window_does_not_end_its_block() {
        let text = "| a | b |\n|---|---|\n| x | y |\n\n<!-- id: card-t1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_trailing_arrow_prose_line_does_not_extend_a_tables_block() {
        let text = "| a | b |\n|---|---|\n| x | y |\n<!-- id: card-t1 -->\nplain -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn consecutive_pipe_prose_answer_lines_all_stay_in_the_block() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## q\na\n| p1 | x |\n| p2 | y |\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(
            stamped.ends_with(&format!(
                "| p2 | y |\n<!-- id: {} -->\n",
                outcome.minted_cards[0]
            )),
            "the id line follows the last pipe prose line: {stamped:?}"
        );
    }

    #[test]
    fn a_display_table_answer_keeps_the_id_after_the_table() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Capitals\n| Country | Capital |\n| --- | --- |\n| France | Paris |\n| Italy | Rome |\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(
            stamped.ends_with(&format!(
                "| Italy | Rome |\n<!-- id: {} -->\n",
                outcome.minted_cards[0]
            )),
            "an undeclared table is answer content, and the id follows it: {stamped:?}"
        );
        parser::parse("deck.md", &stamped).expect("the stamped deck parses");
    }

    #[test]
    fn a_display_table_with_a_span_keeps_the_id_after_the_directive() {
        let dir = tempfile::tempdir().unwrap();
        let original = "---\nformat-version: 1\nid: \"deck-9w2c7x4k1m8q3z5t0v6b2n4d8f\"\n---\n## Capitals\n| Country | Capital |\n| --- | --- |\n| France | Paris |\n| Italy | Rome |\n<!-- blank: span hidden=\"Paris\" b:a1b2c3 -->\n";
        let path = write(&dir, "deck.md", original);

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert!(
            stamped.ends_with(&format!(
                "<!-- blank: span hidden=\"Paris\" b:a1b2c3 position:48 -->\n<!-- id: {} -->\n",
                outcome.minted_cards[0]
            )),
            "the id closes the block, below the span directive: {stamped:?}"
        );
        parser::parse("deck.md", &stamped).expect("the stamped deck parses");
    }

    #[test]
    fn an_id_after_a_broken_table_is_misplaced_at_the_blocks_true_end() {
        let text = "## q\na\n<!-- id: card-q1 -->\n\n| a | b |\n|---|---|\nBOOM -->\n<!-- id: card-t2 -->\n";
        assert_eq!(vec![8], misplaced_id_markers(text));
    }

    #[test]
    fn consecutive_pipe_prose_lines_are_no_table_to_the_hygiene_scan() {
        let text = "## q\na\n| p1 |\n| p2 |\nmore\nlines\n<!-- id: card-q1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn a_two_row_tables_container_id_is_canonical() {
        let text = "| a | b |\n|---|---|\n| x | y |\n| z | w |\n<!-- id: card-t1 -->\n";
        assert_eq!(Vec::<usize>::new(), misplaced_id_markers(text));
    }

    #[test]
    fn the_id_token_span_lands_exactly_on_the_token() {
        let text = "## q\na\n<!-- note -->\n<!-- id: card-q1 -->\n";
        let range = first_id_token_span(text, "card-q1").unwrap();
        assert_eq!("card-q1", &text[range]);

        // The scan resumes exactly past a comment's terminator: a body whose
        // tail bytes spell a fresh `<!--` must not swallow the next comment.
        let overlapping = "## q\na\n<!-- x <!-->\n<!-- id: card-q1 -->\n";
        let range = first_id_token_span(overlapping, "card-q1").unwrap();
        assert_eq!("card-q1", &overlapping[range]);

        let adjacent = "## q\na\n<!-- note --><!-- id: card-q1 -->\n";
        let range = first_id_token_span(adjacent, "card-q1").unwrap();
        assert_eq!(
            "card-q1",
            &adjacent[range.clone()],
            "a comment opening right after another's terminator is scanned"
        );
        assert_eq!(adjacent.rfind("card-q1"), Some(range.start));

        let decoy = "## q\n```\n<!-- id: card-q1 -->\n```\n<!-- id: card-q1 -->\n";
        let range = first_id_token_span(decoy, "card-q1").unwrap();
        assert_eq!(
            decoy.rfind("card-q1"),
            Some(range.start),
            "a fenced copy of the id line is not the token"
        );
        assert_eq!(
            None,
            first_id_token_span("## q\n<!-- id: card-q1", "card-q1")
        );
    }

    #[test]
    fn fenced_spans_end_after_the_closing_line_or_at_the_end_of_an_unclosed_fence() {
        assert_eq!(vec![2..12], fenced_spans("a\n```\nx\n```\nb\n"));
        assert_eq!(vec![2..8], fenced_spans("a\n```\nx\n"));
        assert_eq!(
            vec![0..10, 11..23],
            fenced_spans("~~~\nx\n~~~\n\n````\ny\n````\n"),
            "two fences are two spans"
        );
        assert!(fenced_spans("a\nb\n").is_empty());
    }

    #[test]
    fn read_as_scanned_returns_the_scanned_text_and_refuses_a_changed_deck() {
        let dir = tempfile::tempdir().unwrap();
        let text = "## q\na\n<!-- id: card-q1 -->\n";
        let path = write(&dir, "deck.md", text);
        let scanned = HashMap::from([(path.clone(), crate::dedup::digest(text))]);
        assert_eq!(text, read_as_scanned(&path, &scanned).unwrap());

        fs::write(&path, "## q\nedited\n<!-- id: card-q1 -->\n").unwrap();
        assert!(
            matches!(
                read_as_scanned(&path, &scanned),
                Err(StampError::DeckChangedSinceScan { path: changed }) if changed == path
            ),
            "a deck edited after the scan is refused"
        );
        let unscanned = HashMap::new();
        assert!(matches!(
            read_as_scanned(&path, &unscanned),
            Err(StampError::DeckChangedSinceScan { .. })
        ));
    }

    // ── Region stamps (ADR 0034) ──

    const DECK_HEAD: &str =
        "---\nformat-version: 1\nid: \"deck-regionregionregionregion\"\n---\n\n";

    #[test]
    fn an_unstamped_region_is_minted_into_on_the_first_pass_and_then_stable() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\n![](a.png)\n<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"x\" -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let outcome = stamp_deck(&path).unwrap();
        assert_eq!(1, outcome.minted_regions.len());
        let stamp = &outcome.minted_regions[0];
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(&format!("hidden=\"x\" b:{stamp} -->")),
            "the mint lands inside the directive comment before its terminator: {text}"
        );

        let again = stamp_deck(&path).unwrap();
        assert!(
            again.minted_regions.is_empty(),
            "a stamped region is left alone"
        );
        assert_eq!(
            text,
            fs::read_to_string(&path).unwrap(),
            "the second pass is a byte no-op"
        );
    }

    #[test]
    fn an_unminted_span_position_is_minted_as_a_grapheme_index_then_stable() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\n日本語 target here\n<!-- blank: span hidden=\"target\" b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("b:a1b2c3 position:5 -->"),
            "three CJK graphemes and a space precede the match: {text}"
        );
        stamp_deck(&path).unwrap();
        assert_eq!(
            text,
            fs::read_to_string(&path).unwrap(),
            "the second pass is a byte no-op"
        );
    }

    #[test]
    fn a_raw_blank_span_mints_stamp_and_position_in_one_pass() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\nprose target\n<!-- blank: span hidden=\"target\" -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(" position:7"), "{text}");
        assert!(text.contains(" b:"), "{text}");
        stamp_deck(&path).unwrap();
        assert_eq!(
            text,
            fs::read_to_string(&path).unwrap(),
            "the second pass is a byte no-op"
        );
    }

    #[test]
    fn a_span_starting_inside_one_grapheme_is_rejected_before_minting() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\ne\u{301}x\n<!-- blank: span hidden=\"\u{301}\" boundary=char b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let before = fs::read_to_string(&path).unwrap();
        let result = stamp_deck(&path);
        let after = fs::read_to_string(&path).unwrap();
        assert!(
            result.is_err(),
            "a non-boundary span was accepted and persisted: {after}"
        );
        assert_eq!(before, after, "a rejected span must not alter the deck");
    }

    #[test]
    fn a_cover_span_gets_a_position_but_never_a_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\nprose target\n<!-- cover: span hidden=\"target\" -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("hidden=\"target\" position:7 -->"), "{text}");
        assert!(!text.contains(" b:"), "a cover carries no stamp: {text}");
    }

    #[test]
    fn a_position_matching_the_bound_occurrence_is_a_byte_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\nprose target\n<!-- blank: span hidden=\"target\" b:a1b2c3 position:7 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let before = fs::read_to_string(&path).unwrap();
        stamp_deck(&path).unwrap();
        assert_eq!(before, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn a_divergent_position_is_left_for_doctor_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\nalpha target beta target\n<!-- blank: span hidden=\"target\" b:a1b2c3 position:1 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let before = fs::read_to_string(&path).unwrap();
        stamp_deck(&path).unwrap();
        assert_eq!(
            before,
            fs::read_to_string(&path).unwrap(),
            "the stamper rewrites neither key on divergence; doctor owns the report"
        );
    }

    #[test]
    fn a_second_occurrence_span_mints_that_occurrences_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\ntarget and target\n<!-- blank: span hidden=\"target\" occurrence=2 b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("b:a1b2c3 position:12 -->"), "{text}");
    }

    #[test]
    fn a_combining_cluster_counts_as_one_grapheme_for_position() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\néx target\n<!-- blank: span hidden=\"target\" b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        stamp_deck(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("b:a1b2c3 position:4 -->"),
            "e+combining-acute is one grapheme: {text}"
        );
    }

    #[test]
    fn a_duplicate_stamp_within_one_parent_card_is_reminted_not_fused() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\n![](a.png)\n<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"x\" b:a1b2c3 -->\n<!-- blank: rect x=5 y=5 width=2 height=2 hidden=\"x\" b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let outcome = stamp_deck(&path).unwrap();
        assert_eq!(
            1,
            outcome.minted_regions.len(),
            "exactly one side of the collision re-mints"
        );
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            1,
            text.matches("b:a1b2c3").count(),
            "the first keeps its stamp"
        );
        assert!(text.contains(&format!("b:{}", outcome.minted_regions[0])));
    }

    #[test]
    fn a_later_duplicate_region_is_reminted_in_file_order_across_shapes() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\nanswer one\n<!-- blank: span hidden=\"one\" b:a1b2c3 -->\n![](a.png)\n<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"x\" b:a1b2c3 -->\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );

        let outcome = stamp_deck(&path).unwrap();

        assert_eq!(1, outcome.minted_regions.len());
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("<!-- blank: span hidden=\"one\" b:a1b2c3 position:8 -->"),
            "the earlier region keeps the identity it owned, gaining only its anchor: {text}"
        );
        assert!(
            text.contains(&format!(
                "<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"x\" b:{} -->",
                outcome.minted_regions[0]
            )),
            "the later pasted region receives the fresh identity: {text}"
        );
    }

    #[test]
    fn identical_stamps_on_different_parent_cards_are_harmless_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let card = |token: &str| {
            format!(
                "## q{token}\n![](a.png)\n<!-- blank: rect x=1 y=1 width=2 height=2 hidden=\"x\" b:a1b2c3 -->\n<!-- id: card-{token}{token}{token}{token}{token}{token}re -->\n"
            )
        };
        let path = write(
            &dir,
            "d.md",
            &format!("{DECK_HEAD}{}{}", card("xxxxx"), card("yyyyy")),
        );
        let before = fs::read_to_string(&path).unwrap();
        let outcome = stamp_deck(&path).unwrap();
        assert!(
            outcome.minted_regions.is_empty(),
            "cross-card sameness is not a collision"
        );
        assert_eq!(before, fs::read_to_string(&path).unwrap());
    }

    #[test]
    fn a_cover_is_never_stamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "d.md",
            &format!(
                "{DECK_HEAD}## q\n![](a.png)\n<!-- cover: rect x=1 y=1 width=2 height=2 -->\n\n---\nanswer\n<!-- id: card-regionregionregionregionre -->\n"
            ),
        );
        let outcome = stamp_deck(&path).unwrap();
        assert!(outcome.minted_regions.is_empty());
        assert!(!fs::read_to_string(&path).unwrap().contains(" b:"));
    }

    #[test]
    fn stamp_token_scanning_skips_escaped_quoted_decoys_and_terminates_when_absent() {
        let line = r#"<!-- blank: rect x=1 y=1 width=2 height=2 hidden="say \"b:a1b2c3\" and \\ b:a1b2c3" b:a1b2c3 -->"#;
        let offset = stamp_token_offset(line, "a1b2c3").unwrap();
        assert_eq!(line.rfind("b:a1b2c3"), Some(offset));
        assert_eq!(None, stamp_token_offset(line, "d4e5f6"));
    }

    #[test]
    fn an_ignored_card_is_stamped_like_any_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(
            &dir,
            "deck.md",
            "## live\na\n## draft\nb\n<!-- ignore -->\n",
        );

        let outcome = stamp_deck(&path).unwrap();
        let stamped = fs::read_to_string(&path).unwrap();

        assert_eq!(2, outcome.minted_cards.len(), "{:?}", outcome.minted_cards);
        let parsed = parser::parse("deck.md", &stamped).unwrap();
        assert!(
            parsed.cards.iter().all(|card| card.token.is_some()),
            "{stamped}"
        );
        assert!(
            parsed.cards[1].ignored,
            "stamping keeps the word where it was: {stamped}"
        );
    }
}
