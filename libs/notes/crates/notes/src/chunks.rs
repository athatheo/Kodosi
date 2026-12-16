use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    num::NonZeroU8,
    sync::Arc,
};

use base64::Engine as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::{Body, Color, Ink, Stroke, StrokeId, Tool, book::Unit, store::Replica};

#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
static BASE64: std::sync::LazyLock<base64::engine::Simd> = std::sync::LazyLock::new(|| {
    base64::engine::Simd::standard(base64::engine::general_purpose::PAD)
});
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
use base64::engine::general_purpose::STANDARD as BASE64;

const SEAL_AT: usize = 64 * 1024;
const FRAGMENT: usize = 8192 * 3;
const MAX_BLOCK: usize = SEAL_AT + 5 * FRAGMENT + 32;
const MAX_EXPANDED: usize = 64 * 1024 * 1024;

type Units = BTreeMap<String, Replica>;
type Blocks = Vec<(String, Unit)>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Part {
    Tail(Block),
    Run {
        block: String,
        first: u32,
        count: u32,
        row: Option<u32>,
    },
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Block {
    encoded: Arc<str>,
    strokes: Arc<[Stroke]>,
}

impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.encoded == other.encoded
    }
}

impl Eq for Block {}

impl Serialize for Block {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encoded)
    }
}

impl<'de> Deserialize<'de> for Block {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        Self::decode(encoded).ok_or_else(|| de::Error::custom("invalid ink block"))
    }
}

fn number(out: &mut Vec<u8>, mut n: u32) {
    while n >= 128 {
        out.push(n as u8 | 128);
        n >>= 7;
    }
    out.push(n as u8);
}

fn read_number(bytes: &mut &[u8]) -> Option<u32> {
    let mut value = 0;
    for shift in (0..32).step_by(7) {
        let b = *bytes.split_off_first()?;
        if shift == 28 && b > 15 {
            return None;
        }
        value |= u32::from(b & 127) << shift;
        if b < 128 {
            return Some(value);
        }
    }
    None
}

const COLORS: [Option<Color>; 7] = [
    None,
    Some(Color::Blue),
    Some(Color::Red),
    Some(Color::Green),
    Some(Color::Orange),
    Some(Color::Purple),
    Some(Color::Yellow),
];

fn encode(out: &mut Vec<u8>, stroke: &Stroke) {
    out.extend_from_slice(&stroke.id.0.to_le_bytes());
    number(out, stroke.width);
    out.push(stroke.subunits.map_or(0, NonZeroU8::get));
    let color = COLORS
        .iter()
        .position(|c| *c == stroke.color)
        .unwrap_or_default() as u8;
    out.push(
        color | (u8::from(stroke.tool.is_some()) << 3) | (u8::from(stroke.row.is_some()) << 4),
    );
    if let Some(row) = stroke.row {
        number(out, row);
    }
    number(out, stroke.points.len() as u32);
    for (i, &n) in stroke.points.iter().enumerate() {
        // Signed coordinate deltas cluster around zero; pressure is unsigned.
        number(
            out,
            if i % 3 == 2 {
                n as u32
            } else {
                ((n << 1) ^ (n >> 31)) as u32
            },
        );
    }
}

impl Block {
    pub(crate) fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    fn bytes(&self) -> usize {
        self.encoded.trim_end_matches('=').len() * 3 / 4
    }

    fn decode(encoded: String) -> Option<Self> {
        if encoded.len() > MAX_BLOCK.div_ceil(3) * 4 {
            return None;
        }
        let data = BASE64.decode(&encoded).ok()?;
        if data.len() > MAX_BLOCK {
            return None;
        }
        let mut bytes = data.as_slice();
        let mut strokes = Vec::new();
        while !bytes.is_empty() {
            let id = u64::from_le_bytes(bytes.split_off(..8)?.try_into().ok()?);
            if id >= 1 << 53 {
                return None;
            }
            let width = read_number(&mut bytes)?;
            let subunits = NonZeroU8::new(*bytes.split_off_first()?);
            let flags = *bytes.split_off_first()?;
            if flags >= 32 {
                return None;
            }
            let color = *COLORS.get((flags & 7) as usize)?;
            let tool = (flags & 8 != 0).then_some(Tool::Marker);
            let row = if flags & 16 == 0 {
                None
            } else {
                Some(read_number(&mut bytes)?)
            };
            let n = read_number(&mut bytes)? as usize;
            if n == 0 || !n.is_multiple_of(3) || n > FRAGMENT || n > bytes.len() {
                return None;
            }
            let mut points = Vec::with_capacity(n);
            for i in 0..n {
                let raw = read_number(&mut bytes)?;
                points.push(if i % 3 == 2 {
                    raw as i32
                } else {
                    ((raw >> 1) as i32) ^ -((raw & 1) as i32)
                });
            }
            strokes.push(Stroke {
                id: StrokeId(id),
                width,
                subunits,
                color,
                tool,
                row,
                points: points.into(),
            });
        }
        Some(Self {
            encoded: encoded.into(),
            strokes: strokes.into(),
        })
    }
}

pub(crate) fn sealed(ink: &Ink) -> bool {
    ink.parts
        .iter()
        .any(|part| matches!(part, Part::Run { .. }))
}

impl Unit {
    pub(crate) fn missing_ink(&self, units: &Units) -> bool {
        self.blocks().any(|name| {
            !matches!(units.get(name).map(|r| &r.local), Some(Unit::Ink { block }) if !block.is_empty())
        })
    }

    fn bodies(&self) -> impl Iterator<Item = &Body> {
        let page = match self {
            Self::Page { body } => Some(body),
            _ => None,
        };
        let week = match self {
            Self::Week { days } => Some(days),
            _ => None,
        };
        page.into_iter()
            .chain(week.into_iter().flat_map(BTreeMap::values))
    }

    fn visit_bodies(
        &mut self,
        mut visit: impl FnMut(&mut Body) -> io::Result<()>,
    ) -> io::Result<()> {
        match self {
            Self::Page { body } => visit(body),
            Self::Week { days } => days.values_mut().try_for_each(visit),
            _ => Ok(()),
        }
    }

    pub(crate) fn blocks(&self) -> impl Iterator<Item = &str> {
        self.bodies()
            .flat_map(|body| body.ink.values())
            .flat_map(|ink| {
                ink.parts.iter().filter_map(|part| match part {
                    Part::Run { block, .. } => Some(block.as_str()),
                    Part::Tail(_) => None,
                })
            })
    }

    pub(crate) fn expanded(&self, units: &Units) -> io::Result<Self> {
        let mut copy = self.clone();
        copy.visit_bodies(|body| expand(body, units))?;
        Ok(copy)
    }
}

pub(crate) fn body(mut body: Body, units: &Units) -> io::Result<Body> {
    expand(&mut body, units)?;
    Ok(body)
}

fn charge(left: &mut usize, stroke: &Stroke) -> io::Result<()> {
    let len = stroke.points.len();
    if len == 0 || !len.is_multiple_of(3) {
        return Err(invalid());
    }
    let bytes = size_of_val(&*stroke.points) + len.div_ceil(FRAGMENT) * size_of::<Stroke>();
    *left = left.checked_sub(bytes).ok_or_else(invalid)?;
    Ok(())
}

pub(crate) fn fits(body: &Body) -> bool {
    let mut left = MAX_EXPANDED;
    body.ink
        .values()
        .flat_map(|ink| &ink.strokes)
        .all(|stroke| charge(&mut left, stroke).is_ok())
}

// An append can reuse the entire sealed prefix. Only the last, still open batch needs encoding.
pub(crate) fn reuse(next: &mut Body, was: &Body, stored: &Body) {
    for (key, ink) in &mut next.ink {
        if let Some(previous) = was.ink.get(key)
            && let Some(old) = stored.ink.get(key)
            && !old.parts.is_empty()
            && ink.strokes.starts_with(&previous.strokes)
        {
            ink.parts.clone_from(&old.parts);
            ink.strokes = ink.strokes.split_off(previous.strokes.len());
        }
    }
}

impl Unit {
    pub(crate) fn edit_content(&self) -> Self {
        fn content(body: &Body) -> Body {
            Body {
                text: body.text.clone(),
                files: body.files.clone(),
                ink: body
                    .ink
                    .iter()
                    .filter_map(|(name, ink)| {
                        ink.sketch.as_ref().map(|paths| {
                            (
                                name.clone(),
                                Ink {
                                    height: ink.height,
                                    sketch: Some(paths.clone()),
                                    ..Ink::default()
                                },
                            )
                        })
                    })
                    .collect(),
            }
        }
        match self {
            Self::Page { body } => Self::Page {
                body: content(body),
            },
            Self::Week { days } => Self::Week {
                days: days
                    .iter()
                    .filter_map(|(day, body)| {
                        let kept = content(body);
                        (!kept.is_blank()).then(|| (day.clone(), kept))
                    })
                    .collect(),
            },
            _ => self.clone(),
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "incomplete ink")
}

fn slice<'a>(part: &'a Part, units: &'a Units) -> io::Result<&'a [Stroke]> {
    match part {
        Part::Tail(data) if data.is_empty() => Err(invalid()),
        Part::Run { count: 0, .. } => Err(invalid()),
        Part::Tail(data) => Ok(&data.strokes),
        Part::Run {
            block,
            first,
            count,
            ..
        } => {
            let Some(Unit::Ink { block }) = units.get(block).map(|r| &r.local) else {
                return Err(invalid());
            };
            let end = first.checked_add(*count).ok_or_else(invalid)?;
            block
                .strokes
                .get(*first as usize..end as usize)
                .ok_or_else(invalid)
        }
    }
}

fn expand(body: &mut Body, units: &Units) -> io::Result<()> {
    let mut budget = MAX_EXPANDED;
    for ink in body.ink.values_mut() {
        if ink.parts.is_empty() {
            for stroke in &ink.strokes {
                charge(&mut budget, stroke)?;
            }
            continue;
        }
        if !ink.strokes.is_empty() {
            return Err(invalid());
        }
        let mut joined = Vec::new();
        let mut may_continue = false;
        for part in std::mem::take(&mut ink.parts) {
            for stroke in slice(&part, units)? {
                charge(&mut budget, stroke)?;
                let row = match part {
                    Part::Run { row, .. } => row,
                    Part::Tail(_) => stroke.row,
                };
                if let Some(last) = ink.strokes.last_mut() {
                    if last.id == stroke.id {
                        if !may_continue
                            || last.width != stroke.width
                            || last.color != stroke.color
                            || last.tool != stroke.tool
                            || last.subunits != stroke.subunits
                            || last.row != row
                        {
                            return Err(invalid());
                        }
                        if joined.is_empty() {
                            joined.extend_from_slice(&last.points);
                        }
                        joined.extend_from_slice(&stroke.points);
                        may_continue = stroke.points.len() == FRAGMENT;
                        continue;
                    }
                    if !joined.is_empty() {
                        last.points = std::mem::take(&mut joined).into();
                    }
                }
                let mut stroke = stroke.clone();
                stroke.row = row;
                may_continue = stroke.points.len() == FRAGMENT;
                ink.strokes.push(stroke);
            }
        }
        if !joined.is_empty()
            && let Some(last) = ink.strokes.last_mut()
        {
            last.points = joined.into();
        }
    }
    Ok(())
}

fn run(parts: &mut Vec<Part>, key: &str, at: u32, row: Option<u32>) {
    if let Some(Part::Run {
        block,
        first,
        count,
        row: previous,
    }) = parts.last_mut()
        && block == key
        && *first + *count == at
        && *previous == row
    {
        *count += 1;
        return;
    }
    parts.push(Part::Run {
        block: key.to_owned(),
        first: at,
        count: 1,
        row,
    });
}

#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    strokes: Vec<Stroke>,
}

impl Tail {
    fn flush(&mut self, parts: &mut Vec<Part>) {
        if self.strokes.is_empty() {
            return;
        }
        parts.push(Part::Tail(Block {
            encoded: BASE64.encode(&self.bytes).into(),
            strokes: std::mem::take(&mut self.strokes).into(),
        }));
        self.bytes.clear();
    }
}

type Index<'a> = HashMap<(StrokeId, usize), (&'a str, u32, &'a Stroke)>;

fn index<'a>(sources: &[&'a Unit], units: &'a Units) -> io::Result<Index<'a>> {
    let mut known = HashMap::new();
    for ink in sources
        .iter()
        .flat_map(|u| u.bodies())
        .flat_map(|b| b.ink.values())
    {
        let mut previous = None;
        let mut fragment = 0;
        for part in &ink.parts {
            for (i, stroke) in slice(part, units)?.iter().enumerate() {
                fragment = if previous == Some(stroke.id) {
                    fragment + 1
                } else {
                    0
                };
                previous = Some(stroke.id);
                if let Part::Run { block, first, .. } = part {
                    known.insert(
                        (stroke.id, fragment),
                        (block.as_str(), first + i as u32, stroke),
                    );
                }
            }
        }
    }
    Ok(known)
}

fn compact(ink: &mut Ink, known: &Index<'_>) -> io::Result<()> {
    if ink.strokes.is_empty() {
        return Ok(());
    }
    let mut tail = Tail::default();
    if let Some(Part::Tail(block)) = ink.parts.last() {
        tail.bytes = BASE64
            .decode(block.encoded.as_bytes())
            .map_err(|_| invalid())?;
        tail.strokes = block.strokes.to_vec();
        ink.parts.pop();
    }
    for stroke in std::mem::take(&mut ink.strokes) {
        for (fragment, points) in stroke.points.chunks(FRAGMENT).enumerate() {
            if let Some(&(key, at, stored)) = known.get(&(stroke.id, fragment))
                && stored.width == stroke.width
                && stored.tool == stroke.tool
                && stored.color == stroke.color
                && stored.subunits == stroke.subunits
                && (std::ptr::eq(stored.points.as_ref(), points)
                    || stored.points.as_ref() == points)
            {
                tail.flush(&mut ink.parts);
                run(&mut ink.parts, key, at, stroke.row);
                continue;
            }
            let mut piece = stroke.clone();
            if stroke.points.len() > FRAGMENT {
                piece.points = points.into();
            }
            encode(&mut tail.bytes, &piece);
            tail.strokes.push(piece);
            if tail.bytes.len() >= SEAL_AT {
                tail.flush(&mut ink.parts);
            }
        }
    }
    tail.flush(&mut ink.parts);
    Ok(())
}

fn seal(ink: &mut Ink, cutoff: usize, new: &mut Blocks) -> io::Result<()> {
    for part in std::mem::take(&mut ink.parts) {
        if let Part::Tail(block) = &part
            && block.bytes() >= cutoff
        {
            let mut id = [0; 16];
            getrandom::fill(&mut id).map_err(io::Error::other)?;
            let key = format!("ink:{:032x}", u128::from_le_bytes(id));
            for (i, stroke) in block.strokes.iter().enumerate() {
                run(&mut ink.parts, &key, i as u32, stroke.row);
            }
            new.push((
                key,
                Unit::Ink {
                    block: block.clone(),
                },
            ));
        } else {
            ink.parts.push(part);
        }
    }
    Ok(())
}

pub(crate) fn archive(unit: &mut Unit, sources: &[&Unit], units: &Units) -> io::Result<Blocks> {
    let needs_index = unit
        .bodies()
        .flat_map(|body| body.ink.values())
        .any(|ink| !ink.strokes.is_empty() && ink.parts.is_empty());
    let known = if needs_index {
        index(sources, units)?
    } else {
        HashMap::new()
    };
    let mut sizes = Vec::new();
    unit.visit_bodies(|body| {
        if !fits(body) {
            return Err(invalid());
        }
        for ink in body.ink.values_mut() {
            compact(ink, &known)?;
            for part in &ink.parts {
                if let Part::Tail(block) = part {
                    sizes.push(block.bytes());
                }
            }
        }
        Ok(())
    })?;
    // All drawings and days share one inline budget. Seal the largest tails first,
    // leaving room to add small strokes without creating a block for every lift.
    let mut new = Vec::new();
    sizes.sort_unstable();
    let mut used = 0;
    if let Some(cutoff) = sizes.into_iter().find(|size| {
        used += size;
        *size >= SEAL_AT || used > 2 * SEAL_AT
    }) {
        unit.visit_bodies(|body| {
            body.ink
                .values_mut()
                .try_for_each(|ink| seal(ink, cutoff, &mut new))
        })?;
    }
    Ok(new)
}

pub(crate) fn references(replica: &Replica) -> impl Iterator<Item = &str> {
    std::iter::once(&replica.local)
        .chain(&replica.base)
        .chain(&replica.unanswered)
        .chain(replica.waiting.iter().map(|(_, unit)| unit))
        .flat_map(Unit::blocks)
}

pub(crate) fn referenced(replica: &Replica) -> BTreeSet<String> {
    references(replica).map(str::to_owned).collect()
}
