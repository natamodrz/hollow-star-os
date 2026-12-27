//! Runs the code.

use crate::names::{Object, ROOT, starts_name};
use crate::value::{Span, Value};
use crate::{Aml, Error, Machine, Problem, Result};

/// Why an operation does not simply go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Return(Value),
    Break,
    Continue,
    Problem(Problem),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

type Step<T> = core::result::Result<T, Failure>;

/// Code that runs now.
pub(crate) struct Frame {
    pub at: usize,
    pub end: usize,
    scope: u16,
    /// Place of 8 local values and 7 arguments.
    slots: u32,
}

const LOCALS: usize = 8;
const SLOTS: usize = 15;
const HEADER: usize = 36;
/// Each one needs some hundred bytes of the stack.
const MAX_DEPTH: u32 = 100;
const MAX_STEPS: u32 = 3_000_000;
/// Batteries may take some seconds. Code that waits longer waits for something that never happens.
pub(crate) const ANSWER_MS: u64 = 15_000;

/// Names of systems that we claim to be, like all others do.
const SYSTEMS: [&[u8]; 8] = [
    b"Windows 2000",
    b"Windows 2001",
    b"Windows 2001 SP1",
    b"Windows 2001 SP2",
    b"Windows 2001 SP3",
    b"Windows 2006",
    b"Windows 2006 SP1",
    b"Windows 2009",
];

impl<M: Machine> Aml<'_, M> {
    /// Reads all definitions of the table that starts at `at`. Parts with problems are left out.
    pub fn load(&mut self, at: usize) -> Result<()> {
        let length = self.code.get(at + 4..at + 8);
        let length = length.map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let end = at + length as usize;
        if !(at + HEADER..=self.code.len()).contains(&end) {
            let problem = Problem::Broken;
            return Err(Error { problem, at });
        }
        self.loading = true;
        self.end = u64::MAX;
        let mut frame = self.frame(at + HEADER, end, ROOT);
        let result = match &mut frame {
            Ok(frame) => self.block(frame, end),
            Err(failure) => Err(*failure),
        };
        self.loading = false;
        self.depth = 0;
        self.forget();
        self.finish(result).map(drop)
    }

    fn finish(&mut self, result: Step<()>) -> Result<Value> {
        let at = core::mem::take(&mut self.trouble);
        match result {
            Ok(()) => Ok(Value::None),
            Err(Failure::Return(value)) => Ok(value),
            Err(Failure::Problem(problem)) => Err(Error { problem, at }),
            Err(_) => Err(Error {
                problem: Problem::Broken,
                at,
            }),
        }
    }

    /// Value of an object below `parent`, for example the result of a method.
    pub fn evaluate(&mut self, parent: u16, name: &[u8; 4], args: &[u64]) -> Result<Value> {
        (self.depth, self.trouble) = (0, 0);
        self.end = self.machine.uptime_ms().saturating_add(self.limit);
        let result = match self.child(parent, name) {
            Some(node) => self.evaluate_node(node, args),
            None => Err(Problem::Missing.into()),
        };
        self.finish(result.and_then(|value| Err(Failure::Return(value))))
    }

    fn evaluate_node(&mut self, node: u16, args: &[u64]) -> Step<Value> {
        let Object::Method { .. } = self.nodes[usize::from(node)].object else {
            return self.read(node);
        };
        let slots = self.new_values(SLOTS)?;
        for (i, arg) in args.iter().enumerate() {
            self.values[slots.start as usize + LOCALS + i] = Value::Number(*arg);
        }
        self.call(node, slots)
    }

    fn frame(&mut self, at: usize, end: usize, scope: u16) -> Step<Frame> {
        let slots = self.new_values(SLOTS)?.start;
        Ok(Frame {
            at,
            end,
            scope,
            slots,
        })
    }

    pub(crate) fn byte(&self, f: &mut Frame) -> Step<u8> {
        if f.at >= f.end {
            return Err(Problem::Broken.into());
        }
        f.at += 1;
        Ok(self.code[f.at - 1])
    }

    fn constant(&self, f: &mut Frame, bytes: u32) -> Step<u64> {
        (0..bytes).try_fold(0, |sum, i| Ok(sum | u64::from(self.byte(f)?) << (8 * i)))
    }

    /// Length of a list of operations or fields.
    fn length(&self, f: &mut Frame) -> Step<usize> {
        let first = usize::from(self.byte(f)?);
        let more = first >> 6;
        if more == 0 {
            return Ok(first);
        }
        (0..more).try_fold(first & 0xF, |sum, i| {
            Ok(sum | usize::from(self.byte(f)?) << (4 + 8 * i))
        })
    }

    /// Where a list that starts with its length ends.
    fn end(&self, f: &mut Frame) -> Step<usize> {
        let start = f.at;
        let end = start + self.length(f)?;
        if end < f.at || end > f.end {
            return Err(Problem::Broken.into());
        }
        Ok(end)
    }

    /// Runs everything up to `end`.
    fn block(&mut self, f: &mut Frame, end: usize) -> Step<()> {
        let outer = core::mem::replace(&mut f.end, end);
        let mut result = Ok(());
        while f.at < end && result.is_ok() {
            result = self.term(f).map(drop);
        }
        f.end = outer;
        result
    }

    /// Runs definitions inside a scope. While loading, problems only affect this scope.
    fn scope(&mut self, f: &mut Frame, end: usize, scope: u16) -> Step<Value> {
        let outer = core::mem::replace(&mut f.scope, scope);
        let result = self.block(f, end);
        f.scope = outer;
        f.at = end;
        match result {
            Err(Failure::Problem(Problem::OutOfMemory)) => Err(Problem::OutOfMemory.into()),
            Err(_) if self.loading => {
                self.skipped += 1;
                Ok(Value::None)
            }
            result => result.map(|()| Value::None),
        }
    }

    /// Runs a method. Its arguments are in `slots`.
    fn call(&mut self, node: u16, slots: Span) -> Step<Value> {
        let (start, end) = match self.nodes[usize::from(node)].object {
            Object::Method { start, end, .. } => (start as usize, end as usize),
            Object::Osi => {
                let name = self.values[slots.start as usize + LOCALS];
                let name = self.bytes(name).unwrap_or(&[]);
                let known = SYSTEMS.contains(&name);
                return Ok(Value::Number(if known { u64::MAX } else { 0 }));
            }
            _ => return Err(Problem::Kind.into()),
        };
        let nodes = self.count;
        let mut f = Frame {
            at: start,
            end,
            scope: node,
            slots: slots.start,
        };
        let result = self.block(&mut f, end);
        self.remove_after(nodes);
        let value = match result {
            Ok(()) => Value::None,
            Err(Failure::Return(value)) => value,
            Err(failure) => return Err(failure),
        };
        // Most methods leave nothing behind.
        if self.top == slots.range().end && !matches!(value, Value::Slot(_)) {
            self.top = slots.start as usize;
        }
        Ok(value)
    }

    /// Value of something with a name.
    pub(crate) fn read(&mut self, node: u16) -> Step<Value> {
        let node = self.resolve(node);
        let Node { parent, first, .. } = self.nodes[usize::from(node)];
        match self.nodes[usize::from(node)].object {
            Object::Value(value) => Ok(value),
            Object::Later => {
                let mut f = self.frame(first as usize, self.code.len(), parent)?;
                let value = self.term(&mut f)?;
                self.nodes[usize::from(node)].object = Object::Value(value);
                Ok(value)
            }
            Object::Field { .. } | Object::Part { .. } => self.read_field(node),
            Object::Method { .. } => {
                let slots = self.new_values(SLOTS)?;
                self.call(node, slots)
            }
            _ => Ok(Value::Node(node)),
        }
    }

    fn term_number(&mut self, f: &mut Frame) -> Step<u64> {
        let value = self.term(f)?;
        self.number(value)
    }

    /// Place where a result goes. `None` if nobody wants it.
    fn target(&mut self, f: &mut Frame) -> Step<Value> {
        let op = self.byte(f)?;
        match op {
            0 => Ok(Value::None),
            0x60..=0x67 => Ok(Value::Slot(f.slots + u32::from(op - 0x60))),
            0x68..=0x6E => {
                let slot = f.slots + LOCALS as u32 + u32::from(op - 0x68);
                // Arguments can be references to variables of the caller.
                let value = self.values[slot as usize];
                Ok(if value.is_reference() {
                    value
                } else {
                    Value::Slot(slot)
                })
            }
            0x5B if self.code.get(f.at) == Some(&0x31) => {
                f.at += 1;
                Ok(Value::None)
            }
            _ if starts_name(op) => {
                f.at -= 1;
                let path = self.path(f)?;
                let node = self.find(f.scope, &path).ok_or(Problem::Missing)?;
                Ok(Value::Node(self.resolve(node)))
            }
            _ => {
                f.at -= 1;
                self.term(f)
            }
        }
    }

    fn term(&mut self, f: &mut Frame) -> Step<Value> {
        self.steps += 1;
        if self.depth >= MAX_DEPTH || self.steps > MAX_STEPS {
            return Err(Problem::Endless.into());
        }
        self.depth += 1;
        let op = self.byte(f);
        let result = op.and_then(|op| match op {
            0x5B => self.extended(f),
            0x06..=0x15 if !matches!(op, 0x0A..=0x0E) => self.definition(f, op),
            0x70..=0x9E => self.operation(f, op),
            _ => self.simple(f, op),
        });
        self.depth -= 1;
        if matches!(result, Err(Failure::Problem(_))) && self.trouble == 0 {
            self.trouble = f.at;
        }
        result
    }

    /// Constants, names, variables and the order of operations.
    fn simple(&mut self, f: &mut Frame, op: u8) -> Step<Value> {
        let number = |number| Ok(Value::Number(number));
        match op {
            0 | 1 => number(op.into()),
            0xFF => number(u64::MAX),
            0x0A => number(self.constant(f, 1)?),
            0x0B => number(self.constant(f, 2)?),
            0x0C => number(self.constant(f, 4)?),
            0x0E => number(self.constant(f, 8)?),
            0x0D => {
                let start = f.at;
                while self.byte(f)? != 0 {}
                let span = self.new_bytes(f.at - 1 - start)?;
                self.bytes[span.range()].copy_from_slice(&self.code[start..f.at - 1]);
                Ok(Value::Text(span))
            }
            0x60..=0x6E => Ok(self.values[f.slots as usize + usize::from(op - 0x60)]),
            0x9F => Err(Failure::Continue),
            0xA5 => Err(Failure::Break),
            0xA4 => Err(Failure::Return(self.term(f)?)),
            0xA3 | 0xCC => Ok(Value::None),
            0xA0 => {
                let end = self.end(f)?;
                let chosen = self.term_number(f)? != 0;
                if chosen {
                    self.block(f, end)?;
                }
                f.at = end;
                if f.at < f.end && self.code[f.at] == 0xA1 {
                    f.at += 1;
                    let end = self.end(f)?;
                    if !chosen {
                        self.block(f, end)?;
                    }
                    f.at = end;
                }
                Ok(Value::None)
            }
            0xA2 => {
                let end = self.end(f)?;
                let start = f.at;
                while self.term_number(f)? != 0 {
                    match self.block(f, end) {
                        Ok(()) | Err(Failure::Continue) => f.at = start,
                        Err(Failure::Break) => break,
                        failure => return failure.map(|()| Value::None),
                    }
                }
                f.at = end;
                Ok(Value::None)
            }
            _ if starts_name(op) => {
                f.at -= 1;
                let path = self.path(f)?;
                let node = self.find(f.scope, &path).ok_or(Problem::Missing)?;
                let node = self.resolve(node);
                let args = match self.nodes[usize::from(node)].object {
                    Object::Method { args, .. } => args,
                    Object::Osi => 1,
                    _ => return self.read(node),
                };
                let slots = self.new_values(SLOTS)?;
                for i in 0..usize::from(args) {
                    let value = self.term(f)?;
                    self.values[slots.start as usize + LOCALS + i] = value;
                }
                self.call(node, slots)
            }
            _ => Err(Problem::Unknown.into()),
        }
    }

    fn definition(&mut self, f: &mut Frame, op: u8) -> Step<Value> {
        match op {
            0x06 => {
                let path = self.path(f)?;
                let node = self.find(f.scope, &path).ok_or(Problem::Missing);
                let alias = self.path(f)?;
                self.define(f.scope, &alias, Object::Alias(node?))?;
            }
            0x08 => {
                let path = self.path(f)?;
                let first = f.at as u32;
                let (used, top) = (self.used, self.top);
                let value = self.term(f)?;
                let object = match value {
                    Value::Number(_) => Object::Value(value),
                    _ if self.loading => Object::Later,
                    _ => Object::Value(value),
                };
                let node = self.define(f.scope, &path, object)?;
                if self.loading {
                    self.nodes[usize::from(node)].first = first;
                    (self.used, self.top) = (used, top);
                }
            }
            0x10 => {
                let end = self.end(f)?;
                let path = self.path(f)?;
                let Some(node) = self.find(f.scope, &path) else {
                    f.at = end;
                    return Ok(Value::None);
                };
                return self.scope(f, end, self.resolve(node));
            }
            0x11 => {
                let end = self.end(f)?;
                let size = self.term_number(f)? as usize;
                let data = end.saturating_sub(f.at);
                let span = self.new_bytes(size.max(data))?;
                let part = span.start as usize..span.start as usize + data;
                self.bytes[part].copy_from_slice(&self.code[f.at..f.at + data]);
                f.at = end;
                return Ok(Value::Buffer(span));
            }
            0x12 | 0x13 => {
                let end = self.end(f)?;
                let count = match op {
                    0x12 => self.byte(f)?.into(),
                    _ => self.term_number(f)? as usize,
                };
                let span = self.new_values(count)?;
                let mut slots = span.range();
                while f.at < end {
                    let value = if starts_name(self.code[f.at]) {
                        let path = self.path(f)?;
                        let node = self.find(f.scope, &path);
                        node.map_or(Value::None, Value::Node)
                    } else {
                        self.term(f)?
                    };
                    self.values[slots.next().ok_or(Problem::Broken)?] = value;
                }
                return Ok(Value::Package(span));
            }
            0x14 => {
                let end = self.end(f)?;
                let path = self.path(f)?;
                let args = self.byte(f)? & 7;
                let (start, end) = (f.at as u32, end as u32);
                f.at = end as usize;
                self.define(f.scope, &path, Object::Method { start, end, args })?;
            }
            0x15 => {
                self.path(f)?;
                self.constant(f, 2)?;
            }
            _ => return Err(Problem::Unknown.into()),
        }
        Ok(Value::None)
    }

    /// Calculations and everything else with one byte.
    fn operation(&mut self, f: &mut Frame, op: u8) -> Step<Value> {
        let truth = |truth| Ok(Value::Number(if truth { u64::MAX } else { 0 }));
        let value = match op {
            0x70 | 0x9D => self.term(f)?,
            0x71 => return self.target(f),
            0x72 | 0x74 | 0x77 | 0x79..=0x7F | 0x85 => {
                let (a, b) = (self.term_number(f)?, self.term_number(f)?);
                let shift = u32::try_from(b).unwrap_or(u32::MAX);
                Value::Number(match op {
                    0x72 => a.wrapping_add(b),
                    0x74 => a.wrapping_sub(b),
                    0x77 => a.wrapping_mul(b),
                    0x79 => a.checked_shl(shift).unwrap_or(0),
                    0x7A => a.checked_shr(shift).unwrap_or(0),
                    0x7B => a & b,
                    0x7C => !(a & b),
                    0x7D => a | b,
                    0x7E => !(a | b),
                    0x7F => a ^ b,
                    _ => a.checked_rem(b).ok_or(Problem::Broken)?,
                })
            }
            0x73 => {
                let (a, b) = (self.term(f)?, self.term(f)?);
                let (a, b) = (self.follow(a)?, self.follow(b)?);
                self.join(a, b)?
            }
            0x84 => {
                let (a, b) = (self.term(f)?, self.term(f)?);
                let (a, b) = (self.follow(a)?, self.follow(b)?);
                // The end of the first list is left out.
                match a {
                    Value::Buffer(Span { start, len }) if len >= 2 => {
                        let len = len - 2;
                        self.join(Value::Buffer(Span { start, len }), b)?
                    }
                    _ => b,
                }
            }
            0x75 | 0x76 => {
                let target = self.target(f)?;
                let old = self.follow(target)?;
                let old = self.number(old)?;
                let new = match op {
                    0x75 => old.wrapping_add(1),
                    _ => old.wrapping_sub(1),
                };
                self.store(target, Value::Number(new))?;
                return Ok(Value::Number(new));
            }
            0x78 => {
                let (a, b) = (self.term_number(f)?, self.term_number(f)?);
                let rest = Value::Number(a.checked_rem(b).ok_or(Problem::Broken)?);
                let target = self.target(f)?;
                self.store(target, rest)?;
                Value::Number(a / b)
            }
            0x80 => Value::Number(!self.term_number(f)?),
            0x81 => Value::Number((64 - self.term_number(f)?.leading_zeros()).into()),
            0x82 => {
                let number = self.term_number(f)?;
                let first = number.trailing_zeros() + 1;
                Value::Number(if number == 0 { 0 } else { first.into() })
            }
            0x83 => {
                let value = self.term(f)?;
                return self.follow(value);
            }
            0x86 => {
                let target = self.target(f)?;
                let value = self.term(f)?;
                let device = match target {
                    Value::Slot(slot) => self.values[slot as usize],
                    target => target,
                };
                if let (Value::Node(node), Ok(what)) = (device, self.number(value)) {
                    self.note(node, what as u8);
                }
                return Ok(Value::None);
            }
            0x87 => {
                let target = self.target(f)?;
                let value = self.follow(target)?;
                let len = match value {
                    Value::Text(span) | Value::Buffer(span) | Value::Package(span) => span.len,
                    _ => return Err(Problem::Kind.into()),
                };
                return Ok(Value::Number(len.into()));
            }
            0x88 => {
                let list = self.term(f)?;
                let list = self.follow(list)?;
                let index = self.term_number(f)?;
                let place = |span: Span| {
                    let inside = index < span.len.into();
                    let place = inside.then(|| span.start + index as u32);
                    place.ok_or(Problem::Broken)
                };
                match list {
                    Value::Package(span) => Value::Slot(place(span)?),
                    Value::Text(span) | Value::Buffer(span) => Value::Byte(place(span)?),
                    _ => return Err(Problem::Kind.into()),
                }
            }
            0x89 => return self.search(f),
            0x8A..=0x8D | 0x8F => {
                let bits = match op {
                    0x8A => 32,
                    0x8B => 16,
                    0x8C => 8,
                    0x8D => 1,
                    _ => 64,
                };
                let buffer = self.term(f)?;
                let index = self.term_number(f)? as u32;
                let first = if bits == 1 { index } else { index * 8 };
                return self.part(f, buffer, first, bits);
            }
            0x8E => {
                let target = self.target(f)?;
                let kind = match target {
                    Value::Node(node) => match self.nodes[usize::from(node)].object {
                        Object::Device => 6,
                        Object::Method { .. } | Object::Osi => 8,
                        Object::Field { .. } => 5,
                        Object::Region { .. } => 10,
                        _ => 0,
                    },
                    _ => 0,
                };
                if kind != 0 {
                    return Ok(Value::Number(kind));
                }
                return Ok(Value::Number(match self.follow(target)? {
                    Value::Number(_) => 1,
                    Value::Text(_) => 2,
                    Value::Buffer(_) => 3,
                    Value::Package(_) => 4,
                    _ => 0,
                }));
            }
            0x90 | 0x91 => {
                let (a, b) = (self.term_number(f)? != 0, self.term_number(f)? != 0);
                return truth(if op == 0x90 { a && b } else { a || b });
            }
            0x92 => return truth(self.term_number(f)? == 0),
            0x93..=0x95 => {
                let (a, b) = (self.term(f)?, self.term(f)?);
                let (a, b) = (self.follow(a)?, self.follow(b)?);
                let order = match (self.bytes(a), self.bytes(b)) {
                    (Some(a), Some(b)) => a.cmp(b),
                    _ => self.number(a)?.cmp(&self.number(b)?),
                };
                return truth(match op {
                    0x93 => order.is_eq(),
                    0x94 => order.is_gt(),
                    _ => order.is_lt(),
                });
            }
            0x96 => {
                let value = self.term(f)?;
                self.make_buffer(value)?
            }
            0x97 | 0x98 => {
                let number = self.term_number(f)?;
                self.write_number(number, if op == 0x97 { 10 } else { 16 })?
            }
            0x99 => Value::Number(self.term_number(f)?),
            0x9C | 0x9E => {
                let list = self.term(f)?;
                let list = self.follow(list)?;
                let start = if op == 0x9E { self.term_number(f)? } else { 0 };
                let len = self.term_number(f)?;
                let (Value::Text(span) | Value::Buffer(span)) = list else {
                    return Err(Problem::Kind.into());
                };
                let start = start.min(span.len.into()) as u32;
                let mut part = Span {
                    start: span.start + start,
                    len: len.min((span.len - start).into()) as u32,
                };
                if op == 0x9C {
                    let mut bytes = self.bytes[part.range()].iter();
                    let end = bytes.position(|byte| *byte == 0);
                    part.len = end.map_or(part.len, |end| end as u32);
                }
                match (op, list) {
                    (0x9E, Value::Buffer(_)) => Value::Buffer(part),
                    _ => Value::Text(part),
                }
            }
            _ => return Err(Problem::Unknown.into()),
        };
        let target = self.target(f)?;
        self.store(target, value)?;
        Ok(value)
    }

    /// Place of the first number in a list that fits two conditions, or all ones.
    fn search(&mut self, f: &mut Frame) -> Step<Value> {
        let list = self.term(f)?;
        let list = self.follow(list)?;
        let conditions = [
            (self.byte(f)?, self.term_number(f)?),
            (self.byte(f)?, self.term_number(f)?),
        ];
        let first = self.term_number(f)?;
        let Value::Package(span) = list else {
            return Err(Problem::Kind.into());
        };
        for index in first..span.len.into() {
            let entry = self.entry(list, index as usize).unwrap_or_default();
            // Entries of another kind never fit.
            let Ok(number) = self.number(entry) else {
                continue;
            };
            if conditions.iter().all(|(condition, other)| match condition {
                0 => true,
                1 => number == *other,
                2 => number <= *other,
                3 => number < *other,
                4 => number >= *other,
                _ => number > *other,
            }) {
                return Ok(Value::Number(index));
            }
        }
        Ok(Value::Number(u64::MAX))
    }

    /// Gives a name to bits of a buffer.
    fn part(&mut self, f: &mut Frame, buffer: Value, first: u32, bits: u32) -> Step<Value> {
        let path = self.path(f)?;
        let (Value::Buffer(span) | Value::Text(span)) = self.follow(buffer)? else {
            return Err(Problem::Kind.into());
        };
        if u64::from(first) + u64::from(bits) > u64::from(span.len) * 8 {
            return Err(Problem::Broken.into());
        }
        let byte = span.start;
        self.define(f.scope, &path, Object::Part { byte, first, bits })?;
        Ok(Value::None)
    }

    /// Everything that starts with 0x5B.
    fn extended(&mut self, f: &mut Frame) -> Step<Value> {
        let op = self.byte(f)?;
        match op {
            0x01 | 0x02 => {
                let path = self.path(f)?;
                if op == 1 {
                    self.byte(f)?;
                }
                self.define(f.scope, &path, Object::Other)?;
            }
            0x12 => {
                let found = match self.code.get(f.at).copied().is_some_and(starts_name) {
                    true => {
                        let path = self.path(f)?;
                        self.find(f.scope, &path).map(Value::Node)
                    }
                    false => Some(self.target(f)?),
                };
                let target = self.target(f)?;
                let Some(found) = found else {
                    return Ok(Value::Number(0));
                };
                self.store(target, found)?;
                return Ok(Value::Number(u64::MAX));
            }
            0x13 => {
                let buffer = self.term(f)?;
                let first = self.term_number(f)? as u32;
                let bits = self.term_number(f)? as u32;
                return self.part(f, buffer, first, bits);
            }
            0x21 => drop(self.term_number(f)?),
            0x22 => {
                let ms = self.term_number(f)?;
                self.machine.sleep(ms.min(1000));
                if self.machine.uptime_ms() > self.end {
                    return Err(Problem::Endless.into());
                }
            }
            // Nobody else runs this code, so locks are always free.
            0x23 => {
                self.target(f)?;
                self.constant(f, 2)?;
                return Ok(Value::Number(0));
            }
            0x24 | 0x26 | 0x27 => drop(self.target(f)?),
            0x25 => {
                self.target(f)?;
                self.term(f)?;
                return Ok(Value::Number(0));
            }
            0x28 | 0x29 => {
                let number = self.term_number(f)?;
                let (from, to) = if op == 0x28 { (16, 10) } else { (10, 16) };
                let (mut rest, mut sum, mut place) = (number, 0u64, 1u64);
                while rest > 0 {
                    sum = sum.wrapping_add((rest % from).wrapping_mul(place));
                    place = place.wrapping_mul(to);
                    rest /= from;
                }
                let target = self.target(f)?;
                self.store(target, Value::Number(sum))?;
                return Ok(Value::Number(sum));
            }
            0x30 => return Ok(Value::Number(2)),
            0x31 => {}
            0x33 => return Ok(Value::Number(self.machine.uptime_ms() * 10_000)),
            0x80 => {
                let path = self.path(f)?;
                let space = self.byte(f)?;
                let (start, _) = (self.term_number(f)?, self.term_number(f)?);
                self.define(f.scope, &path, Object::Region { space, start })?;
            }
            0x81 | 0x86 | 0x87 => self.fields(f, op)?,
            0x82..=0x85 => {
                let end = self.end(f)?;
                let path = self.path(f)?;
                let (object, more) = match op {
                    0x82 => (Object::Device, 0),
                    0x83 => (Object::Other, 6),
                    0x84 => (Object::Other, 3),
                    _ => (Object::Other, 0),
                };
                self.constant(f, more)?;
                let node = self.define(f.scope, &path, object)?;
                return self.scope(f, end, node);
            }
            _ => return Err(Problem::Unknown.into()),
        }
        Ok(Value::None)
    }

    /// Names for the bits of a region.
    fn fields(&mut self, f: &mut Frame, op: u8) -> Step<()> {
        let end = self.end(f)?;
        let path = self.path(f)?;
        let region = self.find(f.scope, &path);
        let mut data = 0;
        if op == 0x86 {
            let path = self.path(f)?;
            data = self.find(f.scope, &path).ok_or(Problem::Missing)?;
        }
        // Banks would need a third register, which batteries do not use.
        let known = op != 0x87;
        if op == 0x87 {
            self.path(f)?;
            self.term(f)?;
        }
        let rule = self.byte(f)? >> 5 & 3;
        let mut first = 0u32;
        while f.at < end {
            match self.byte(f)? {
                0 => first = first.wrapping_add(self.length(f)? as u32),
                1 => drop(self.constant(f, 2)?),
                3 => drop(self.constant(f, 3)?),
                2 => {
                    if self.code[f.at] == 0x11 {
                        self.term(f)?;
                    } else {
                        self.path(f)?;
                    }
                }
                _ => {
                    f.at -= 1;
                    let path = self.path(f)?;
                    let bits = self.length(f)? as u32;
                    let object = match region {
                        Some(region) if known => Object::Field {
                            region,
                            data,
                            first,
                            bits,
                            rule,
                        },
                        _ => Object::Other,
                    };
                    self.define(f.scope, &path, object)?;
                    first = first.wrapping_add(bits);
                }
            }
        }
        f.at = end;
        Ok(())
    }

    /// One byte of a region, or of the registers behind an index.
    fn region_byte(&mut self, region: u16, data: u16, at: u32, new: Option<u8>) -> Step<u8> {
        if data != 0 {
            self.write_field(region, Value::Number(at.into()))?;
            if let Some(new) = new {
                self.write_field(data, Value::Number(new.into()))?;
                return Ok(new);
            }
            let value = self.read_field(data)?;
            return Ok(self.number(value)? as u8);
        }
        let Object::Region { space, start } = self.nodes[usize::from(region)].object else {
            return Err(Problem::Kind.into());
        };
        let address = start.wrapping_add(at.into());
        match new {
            Some(new) => {
                self.machine.write(space, address, new);
                Ok(new)
            }
            None => Ok(self.machine.read(space, address)),
        }
    }

    fn read_field(&mut self, node: u16) -> Step<Value> {
        let object = self.nodes[usize::from(node)].object;
        let (first, bits) = match object {
            Object::Field { first, bits, .. } | Object::Part { first, bits, .. } => (first, bits),
            _ => return Err(Problem::Kind.into()),
        };
        // Large fields are buffers.
        let large = match bits > 64 {
            true => Some(self.new_bytes(bits.div_ceil(8) as usize)?),
            false => None,
        };
        let mut number = 0;
        for i in first / 8..(first + bits).div_ceil(8) {
            let byte = match object {
                Object::Field { region, data, .. } => self.region_byte(region, data, i, None)?,
                Object::Part { byte, .. } => self.bytes[(byte + i) as usize],
                _ => 0,
            };
            // Place of the byte in the result, which can be before its start.
            let shift = i as i32 * 8 - first as i32;
            match large {
                Some(span) => {
                    let place = span.start as usize + shift.max(0) as usize / 8;
                    let cut = shift.rem_euclid(8) as u32;
                    if shift >= 0 {
                        self.bytes[place] |= byte << cut;
                        if cut > 0 && place + 1 < span.range().end {
                            self.bytes[place + 1] |= byte >> (8 - cut);
                        }
                    } else {
                        self.bytes[place] |= byte >> (8 - cut);
                    }
                }
                None if shift < 0 => number |= u64::from(byte) >> -shift,
                None => number |= u64::from(byte) << shift,
            }
        }
        Ok(match large {
            Some(span) => Value::Buffer(span),
            None if bits < 64 => Value::Number(number & ((1 << bits) - 1)),
            None => Value::Number(number),
        })
    }

    pub(crate) fn write_field(&mut self, node: u16, value: Value) -> Step<()> {
        let object = self.nodes[usize::from(node)].object;
        let (first, bits, rule) = match object {
            Object::Field {
                first, bits, rule, ..
            } => (first, bits, rule),
            Object::Part { first, bits, .. } => (first, bits, 0),
            _ => return Err(Problem::Kind.into()),
        };
        let value = self.make_buffer(value)?;
        let bit = |aml: &Self, i: u32| {
            let byte = aml.bytes(value).and_then(|b| b.get(i as usize / 8));
            byte.is_some_and(|byte| byte >> (i % 8) & 1 != 0)
        };
        for i in first / 8..(first + bits).div_ceil(8) {
            let whole = i * 8 >= first && i * 8 + 8 <= first + bits;
            let mut byte = match (object, rule) {
                _ if whole => 0,
                (Object::Part { byte, .. }, _) => self.bytes[(byte + i) as usize],
                (Object::Field { region, data, .. }, 0) => {
                    self.region_byte(region, data, i, None)?
                }
                (_, 1) => 0xFF,
                _ => 0,
            };
            for place in 0..8 {
                let at = i * 8 + place;
                if (first..first + bits).contains(&at) {
                    let set = u8::from(bit(self, at - first)) << place;
                    byte = byte & !(1 << place) | set;
                }
            }
            match object {
                Object::Field { region, data, .. } => {
                    self.region_byte(region, data, i, Some(byte))?;
                }
                Object::Part { byte: start, .. } => self.bytes[(start + i) as usize] = byte,
                _ => {}
            }
        }
        Ok(())
    }
}

use crate::names::Node;
