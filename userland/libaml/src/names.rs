//! Tree of everything that has a name.

use crate::run::{ANSWER_MS, Failure, Frame};
use crate::value::Value;
use crate::{Aml, Error, Machine, Memory, NOTICES, Problem, Result};

pub(crate) const ROOT: u16 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Object {
    #[default]
    Scope,
    Device,
    /// The value has not been read from the code yet.
    Later,
    Value(Value),
    Method {
        start: u32,
        end: u32,
        args: u8,
    },
    /// Built-in method that tells which systems we are like.
    Osi,
    Region {
        space: u8,
        start: u64,
    },
    /// Bits of a region. With `data`, `region` is a field that chooses a byte of `data`.
    Field {
        region: u16,
        data: u16,
        first: u32,
        bits: u32,
        rule: u8,
    },
    /// Bits of a buffer, from a byte on.
    Part {
        byte: u32,
        first: u32,
        bits: u32,
    },
    Alias(u16),
    Other,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Node {
    name: [u8; 4],
    pub(crate) parent: u16,
    /// First child, and next child of the parent. 0 means none.
    child: u16,
    next: u16,
    /// Place of the first value in the code.
    pub(crate) first: u32,
    pub(crate) object: Object,
}

/// Name in the code.
#[derive(Clone, Copy)]
pub(crate) struct Path {
    from_root: bool,
    up: usize,
    start: usize,
    count: usize,
}

pub(crate) fn starts_name(byte: u8) -> bool {
    matches!(byte, b'A'..=b'Z' | b'_' | b'\\' | b'^' | 0x2E | 0x2F)
}

impl<'a, M: Machine> Aml<'a, M> {
    /// `code` can have several tables.
    pub fn new(code: &'a [u8], memory: Memory<'a>, machine: M) -> Result<Self> {
        let mut aml = Self {
            code,
            nodes: memory.nodes,
            count: 1,
            bytes: memory.bytes,
            used: 0,
            values: memory.values,
            top: 0,
            loading: false,
            depth: 0,
            steps: 0,
            limit: ANSWER_MS,
            end: u64::MAX,
            trouble: 0,
            notices: [(0, 0); NOTICES],
            noticed: 0,
            skipped: 0,
            machine,
        };
        let full = Error {
            problem: Problem::OutOfMemory,
            at: 0,
        };
        *aml.nodes.first_mut().ok_or(full)? = Node::default();
        for name in [b"_SB_", b"_SI_", b"_TZ_", b"_PR_", b"_GPE"] {
            aml.add(ROOT, *name, Object::Scope).map_err(|_| full)?;
        }
        let revision = Object::Value(Value::Number(2));
        let others = [
            (b"_REV", revision),
            (b"_OSI", Object::Osi),
            (b"_GL_", Object::Other),
        ];
        for (name, object) in others {
            aml.add(ROOT, *name, object).map_err(|_| full)?;
        }
        Ok(aml)
    }

    pub(crate) fn add(
        &mut self,
        parent: u16,
        name: [u8; 4],
        object: Object,
    ) -> core::result::Result<u16, Failure> {
        let index = u16::try_from(self.count).map_err(|_| Problem::OutOfMemory)?;
        let next = self.nodes[usize::from(parent)].child;
        let free = self.nodes.get_mut(self.count);
        *free.ok_or(Problem::OutOfMemory)? = Node {
            name,
            parent,
            child: 0,
            next,
            first: 0,
            object,
        };
        self.nodes[usize::from(parent)].child = index;
        self.count += 1;
        Ok(index)
    }

    /// Removes the newest nodes.
    pub(crate) fn remove_after(&mut self, count: usize) {
        while self.count > count {
            self.count -= 1;
            let node = self.nodes[self.count];
            self.nodes[usize::from(node.parent)].child = node.next;
        }
    }

    pub fn child(&self, parent: u16, name: &[u8; 4]) -> Option<u16> {
        let mut index = self.nodes[usize::from(parent)].child;
        while index != 0 {
            let node = &self.nodes[usize::from(index)];
            if node.name == *name {
                return Some(index);
            }
            index = node.next;
        }
        None
    }

    pub(crate) fn is_method(&self, node: u16) -> bool {
        matches!(self.nodes[usize::from(node)].object, Object::Method { .. })
    }

    pub fn parent(&self, node: u16) -> u16 {
        self.nodes[usize::from(node)].parent
    }

    /// All devices.
    pub fn devices(&self) -> impl Iterator<Item = u16> {
        let nodes = self.nodes[..self.count].iter().zip(0..);
        nodes
            .filter(|(node, _)| node.object == Object::Device)
            .map(|(_, index)| index)
    }

    pub fn nodes(&self) -> usize {
        self.count
    }

    pub fn name(&self, node: u16) -> &str {
        core::str::from_utf8(&self.nodes[usize::from(node)].name).unwrap_or("?")
    }

    pub(crate) fn path(&self, f: &mut Frame) -> core::result::Result<Path, Failure> {
        let (mut from_root, mut up) = (false, 0);
        let count = loop {
            match self.byte(f)? {
                b'\\' => from_root = true,
                b'^' => up += 1,
                0 => break 0,
                0x2E => break 2,
                0x2F => break self.byte(f)?.into(),
                b'A'..=b'Z' | b'_' => {
                    f.at -= 1;
                    break 1;
                }
                _ => return Err(Problem::Broken.into()),
            }
        };
        let start = f.at;
        f.at += count * 4;
        if f.at > f.end {
            return Err(Problem::Broken.into());
        }
        Ok(Path {
            from_root,
            up,
            start,
            count,
        })
    }

    fn segment(&self, path: &Path, index: usize) -> [u8; 4] {
        let at = path.start + index * 4;
        [
            self.code[at],
            self.code[at + 1],
            self.code[at + 2],
            self.code[at + 3],
        ]
    }

    fn start(&self, scope: u16, path: &Path) -> u16 {
        if path.from_root {
            return ROOT;
        }
        (0..path.up).fold(scope, |node, _| self.parent(node))
    }

    /// Single names are also looked for in all parents.
    pub(crate) fn find(&self, scope: u16, path: &Path) -> Option<u16> {
        let mut scope = self.start(scope, path);
        if path.count == 1 && !path.from_root && path.up == 0 {
            let name = self.segment(path, 0);
            loop {
                let found = self.child(scope, &name);
                if found.is_some() || scope == ROOT {
                    return found;
                }
                scope = self.parent(scope);
            }
        }
        for i in 0..path.count {
            scope = self.child(self.resolve(scope), &self.segment(path, i))?;
        }
        Some(scope)
    }

    /// What an alias stands for.
    pub(crate) fn resolve(&self, node: u16) -> u16 {
        match self.nodes[usize::from(node)].object {
            Object::Alias(other) => other,
            _ => node,
        }
    }

    /// Creates an object, or replaces one with the same name.
    pub(crate) fn define(
        &mut self,
        scope: u16,
        path: &Path,
        object: Object,
    ) -> core::result::Result<u16, Failure> {
        let Some(last) = path.count.checked_sub(1) else {
            return Ok(self.start(scope, path));
        };
        let mut parent = self.start(scope, path);
        for i in 0..last {
            let next = self.child(self.resolve(parent), &self.segment(path, i));
            parent = next.ok_or(Problem::Missing)?;
        }
        let name = self.segment(path, last);
        match self.child(parent, &name) {
            Some(node) => {
                self.nodes[usize::from(node)].object = object;
                Ok(node)
            }
            None => self.add(parent, name, object),
        }
    }

    pub(crate) fn note(&mut self, node: u16, what: u8) {
        if self.noticed == NOTICES {
            self.notices.rotate_left(1);
            self.noticed -= 1;
        }
        self.notices[self.noticed] = (node, what);
        self.noticed += 1;
    }

    /// The oldest thing that the code has told: the device and the number of what happened.
    pub fn notice(&mut self) -> Option<(u16, u8)> {
        self.noticed = self.noticed.checked_sub(1)?;
        let first = self.notices[0];
        self.notices.rotate_left(1);
        Some(first)
    }

    /// Gives back the memory of all strings, buffers and packages.
    pub fn forget(&mut self) {
        for node in &mut self.nodes[..self.count] {
            match node.object {
                Object::Value(Value::Number(_)) => {}
                Object::Value(_) | Object::Later if node.first != 0 => {
                    node.object = Object::Later;
                }
                Object::Value(_) => node.object = Object::Value(Value::None),
                Object::Part { .. } => node.object = Object::Other,
                _ => {}
            }
        }
        (self.used, self.top) = (0, 0);
        self.steps = 0;
    }
}
