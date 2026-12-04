//! Numbers, strings, buffers and packages.

use crate::names::Object;
use crate::run::Failure;
use crate::{Aml, Machine, Problem};

/// Part of the memory for bytes or values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

impl Span {
    pub fn range(self) -> core::ops::Range<usize> {
        self.start as usize..self.start as usize + self.len as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Value {
    #[default]
    None,
    Number(u64),
    Text(Span),
    Buffer(Span),
    Package(Span),
    /// Reference to a value, for example in a package.
    Slot(u32),
    /// Reference to one byte of a buffer.
    Byte(u32),
    /// Reference to something with a name.
    Node(u16),
}

impl Value {
    pub fn is_reference(self) -> bool {
        matches!(self, Self::Slot(_) | Self::Byte(_) | Self::Node(_))
    }
}

impl<M: Machine> Aml<'_, M> {
    pub(crate) fn new_bytes(&mut self, len: usize) -> Result<Span, Failure> {
        let end = self.used.checked_add(len).ok_or(Problem::OutOfMemory)?;
        let free = self.bytes.get_mut(self.used..end);
        free.ok_or(Problem::OutOfMemory)?.fill(0);
        let start = core::mem::replace(&mut self.used, end) as u32;
        let len = len as u32;
        Ok(Span { start, len })
    }

    pub(crate) fn new_values(&mut self, len: usize) -> Result<Span, Failure> {
        let end = self.top.checked_add(len).ok_or(Problem::OutOfMemory)?;
        let free = self.values.get_mut(self.top..end);
        free.ok_or(Problem::OutOfMemory)?.fill(Value::None);
        let start = core::mem::replace(&mut self.top, end) as u32;
        let len = len as u32;
        Ok(Span { start, len })
    }

    /// Bytes of a string or buffer.
    pub fn bytes(&self, value: Value) -> Option<&[u8]> {
        match value {
            Value::Text(span) | Value::Buffer(span) => self.bytes.get(span.range()),
            _ => None,
        }
    }

    /// Entry of a package.
    pub fn entry(&self, package: Value, index: usize) -> Option<Value> {
        match package {
            Value::Package(span) => self.values.get(span.range())?.get(index).copied(),
            _ => None,
        }
    }

    pub(crate) fn follow(&mut self, value: Value) -> Result<Value, Failure> {
        match value {
            Value::Slot(slot) => Ok(self.values[slot as usize]),
            Value::Byte(byte) => Ok(Value::Number(self.bytes[byte as usize].into())),
            Value::Node(node) => self.read(node),
            value => Ok(value),
        }
    }

    pub fn number(&mut self, value: Value) -> Result<u64, Failure> {
        let mut value = value;
        // References can lead to other ones.
        for _ in 0..4 {
            match value {
                Value::Number(number) => return Ok(number),
                Value::Buffer(_) => {
                    let bytes = self.bytes(value).unwrap_or(&[]).iter().take(8);
                    return Ok(bytes.rev().fold(0, |sum, byte| sum << 8 | u64::from(*byte)));
                }
                Value::Text(_) => {
                    let digits = self.bytes(value).unwrap_or(&[]).iter();
                    let digits = digits.map_while(|byte| char::from(*byte).to_digit(16));
                    return Ok(digits.fold(0, |sum, digit| sum << 4 | u64::from(digit)));
                }
                Value::None | Value::Package(_) => return Err(Problem::Kind.into()),
                reference => value = self.follow(reference)?,
            }
        }
        Err(Problem::Kind.into())
    }

    /// Copies strings, buffers and packages, so that they can change independently.
    pub(crate) fn copy(&mut self, value: Value) -> Result<Value, Failure> {
        Ok(match value {
            Value::Text(old) | Value::Buffer(old) => {
                let new = self.new_bytes(old.len as usize)?;
                self.bytes.copy_within(old.range(), new.start as usize);
                match value {
                    Value::Text(_) => Value::Text(new),
                    _ => Value::Buffer(new),
                }
            }
            Value::Package(old) => {
                let new = self.new_values(old.len as usize)?;
                self.values.copy_within(old.range(), new.start as usize);
                Value::Package(new)
            }
            value => value,
        })
    }

    /// Writes to a reference. Nothing happens if there is none.
    pub(crate) fn store(&mut self, target: Value, value: Value) -> Result<(), Failure> {
        match target {
            Value::Slot(slot) => self.values[slot as usize] = self.copy(value)?,
            Value::Byte(byte) => self.bytes[byte as usize] = self.number(value)? as u8,
            Value::Node(node) => match self.nodes[usize::from(node)].object {
                Object::Field { .. } | Object::Part { .. } => self.write_field(node, value)?,
                Object::Value(old) => {
                    let new = match (old, value) {
                        // Variables with numbers keep their kind.
                        (Value::Number(_), Value::Text(_) | Value::Buffer(_)) => {
                            Value::Number(self.number(value)?)
                        }
                        _ => self.copy(value)?,
                    };
                    self.nodes[usize::from(node)].object = Object::Value(new);
                }
                Object::Later => {
                    let new = self.copy(value)?;
                    self.nodes[usize::from(node)].object = Object::Value(new);
                }
                _ => return Err(Problem::Kind.into()),
            },
            _ => {}
        }
        Ok(())
    }

    /// Joins two strings or buffers.
    pub(crate) fn join(&mut self, first: Value, second: Value) -> Result<Value, Failure> {
        let text = matches!(first, Value::Text(_));
        let mut parts = [first, second];
        for part in &mut parts {
            if let Value::Number(number) = *part {
                *part = match text {
                    true => self.write_number(number, 16)?,
                    false => self.make_buffer(*part)?,
                };
            }
        }
        let start = self.used as u32;
        let mut len = 0;
        for part in parts {
            match self.copy(part)? {
                Value::Text(span) | Value::Buffer(span) => len += span.len,
                _ => return Err(Problem::Kind.into()),
            }
        }
        let span = Span { start, len };
        Ok(match text {
            true => Value::Text(span),
            false => Value::Buffer(span),
        })
    }

    pub(crate) fn make_buffer(&mut self, value: Value) -> Result<Value, Failure> {
        match value {
            Value::Buffer(_) => Ok(value),
            Value::Text(span) => Ok(Value::Buffer(span)),
            _ => {
                let number = self.number(value)?;
                let span = self.new_bytes(8)?;
                self.bytes[span.range()].copy_from_slice(&number.to_le_bytes());
                Ok(Value::Buffer(span))
            }
        }
    }

    pub(crate) fn write_number(&mut self, number: u64, base: u64) -> Result<Value, Failure> {
        let mut rest = number;
        let mut digits = 1;
        while rest >= base {
            rest /= base;
            digits += 1;
        }
        let span = self.new_bytes(digits)?;
        rest = number;
        for byte in self.bytes[span.range()].iter_mut().rev() {
            *byte = b"0123456789ABCDEF"[(rest % base) as usize];
            rest /= base;
        }
        Ok(Value::Text(span))
    }
}
