//! Responsive Flex & Grid layout tree for Neutron (`#![no_std]`).

use libdelta_ui::{Rect, Text};

use crate::style::{Align, Direction, Display, Style};

/// Kind of widget stored in a Neutron [`Tree`] node.
#[derive(Clone, Copy)]
pub enum Widget {
    Container,
    Label(Text<96>),
    Button {
        label: Text<48>,
        action: u32,
    },
    Toggle {
        label: Text<48>,
        checked: bool,
        action: u32,
    },
    Progress {
        percent: u8,
    },
    ListItem {
        label: Text<64>,
        selected: bool,
        action: u32,
    },
}

#[derive(Clone, Copy)]
pub struct Node {
    pub widget: Widget,
    pub style: Style,
    pub hover_style: Option<Style>,
    pub rect: Rect,
    pub parent: Option<usize>,
    pub first_child: Option<usize>,
    pub next_sibling: Option<usize>,
}

impl Node {
    fn empty() -> Self {
        Self {
            widget: Widget::Container,
            style: Style::default(),
            hover_style: None,
            rect: Rect::new(0, 0, 0, 0),
            parent: None,
            first_child: None,
            next_sibling: None,
        }
    }

    pub fn action(&self) -> Option<u32> {
        match self.widget {
            Widget::Button { action, .. }
            | Widget::Toggle { action, .. }
            | Widget::ListItem { action, .. } => Some(action),
            _ => None,
        }
    }
}

/// Fixed-capacity widget tree (`N` nodes, zero heap allocation).
pub struct Tree<const N: usize> {
    nodes: [Node; N],
    len: usize,
}

impl<const N: usize> Default for Tree<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Tree<N> {
    pub fn new() -> Self {
        Self {
            nodes: [Node::empty(); N],
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes[..self.len]
    }

    pub fn get(&self, id: usize) -> Option<&Node> {
        self.nodes.get(id).filter(|_| id < self.len)
    }

    /// Appends a node under `parent` (`None` for the root node) and returns its index.
    pub fn add(
        &mut self,
        parent: Option<usize>,
        widget: Widget,
        style: Style,
        hover_style: Option<Style>,
    ) -> usize {
        let id = self.len;
        if id >= N {
            return N.saturating_sub(1);
        }
        self.nodes[id] = Node {
            widget,
            style,
            hover_style,
            rect: Rect::new(0, 0, 0, 0),
            parent,
            first_child: None,
            next_sibling: None,
        };
        self.len += 1;
        if let Some(p) = parent
            && p < id
        {
            if let Some(mut cur) = self.nodes[p].first_child {
                while let Some(next) = self.nodes[cur].next_sibling {
                    cur = next;
                }
                self.nodes[cur].next_sibling = Some(id);
            } else {
                self.nodes[p].first_child = Some(id);
            }
        }
        id
    }

    /// Recomputes every node's [`Rect`] inside `viewport` (called on initial build and every resize).
    pub fn layout(&mut self, viewport: Rect) {
        if self.len == 0 {
            return;
        }
        self.layout_node(0, viewport);
    }

    fn layout_node(&mut self, id: usize, area: Rect) {
        let style = self.nodes[id].style;
        let m = style.margin;
        let own = Rect::new(
            area.x + m,
            area.y + m,
            (area.w - 2 * m).max(0),
            (area.h - 2 * m).max(0),
        );
        self.nodes[id].rect = own;

        let p = style.padding;
        let inner = Rect::new(
            own.x + p,
            own.y + p,
            (own.w - 2 * p).max(0),
            (own.h - 2 * p).max(0),
        );

        let mut children = [0usize; 64];
        let mut count = 0usize;
        let mut cur = self.nodes[id].first_child;
        while let Some(c) = cur {
            if count < children.len() {
                children[count] = c;
                count += 1;
            }
            cur = self.nodes[c].next_sibling;
        }
        if count == 0 {
            return;
        }
        let kids = &children[..count];
        match style.display {
            Display::Grid => self.layout_grid(kids, inner, style.grid_columns.max(1), style.gap),
            Display::Flex | Display::Block => {
                let dir = if style.display == Display::Block {
                    Direction::Column
                } else {
                    style.direction
                };
                self.layout_flex(kids, inner, dir, style.gap, style.align_items);
            }
        }
    }

    fn layout_grid(&mut self, kids: &[usize], inner: Rect, cols: usize, gap: i32) {
        let rows = kids.len().div_ceil(cols).max(1);
        let total_gx = gap * (cols as i32 - 1).max(0);
        let total_gy = gap * (rows as i32 - 1).max(0);
        let cell_w = ((inner.w - total_gx) / cols as i32).max(1);
        let cell_h = ((inner.h - total_gy) / rows as i32).max(1);
        for (i, &child) in kids.iter().enumerate() {
            let c = (i % cols) as i32;
            let r = (i / cols) as i32;
            let x = inner.x + c * (cell_w + gap);
            let y = inner.y + r * (cell_h + gap);
            // Stretch last column/row to absorb integer division remainder cleanly.
            let w = if c as usize + 1 == cols {
                (inner.x + inner.w - x).max(1)
            } else {
                cell_w
            };
            let h = if r as usize + 1 == rows {
                (inner.y + inner.h - y).max(1)
            } else {
                cell_h
            };
            self.layout_node(child, Rect::new(x, y, w, h));
        }
    }

    fn layout_flex(&mut self, kids: &[usize], inner: Rect, dir: Direction, gap: i32, align: Align) {
        let total_gap = gap * (kids.len() as i32 - 1).max(0);
        let main_avail = match dir {
            Direction::Row => inner.w - total_gap,
            Direction::Column => inner.h - total_gap,
        }
        .max(0);

        let mut fixed_sum = 0i32;
        let mut grow_sum = 0i32;
        for &child in kids {
            let st = self.nodes[child].style;
            let fixed = match dir {
                Direction::Row => st.width,
                Direction::Column => st.height,
            };
            if fixed > 0 {
                fixed_sum += fixed;
            } else {
                grow_sum += st.flex_grow.max(1);
            }
        }
        let flex_rem = (main_avail - fixed_sum).max(0);
        let mut cursor = match dir {
            Direction::Row => inner.x,
            Direction::Column => inner.y,
        };

        for (i, &child) in kids.iter().enumerate() {
            let st = self.nodes[child].style;
            let fixed = match dir {
                Direction::Row => st.width,
                Direction::Column => st.height,
            };
            let main_len = if fixed > 0 {
                fixed
            } else if i + 1 == kids.len() && grow_sum > 0 {
                let end = match dir {
                    Direction::Row => inner.x + inner.w,
                    Direction::Column => inner.y + inner.h,
                };
                (end - cursor).max(0)
            } else if grow_sum > 0 {
                flex_rem * st.flex_grow.max(1) / grow_sum
            } else {
                0
            };

            let rect = match dir {
                Direction::Row => {
                    let h = if st.height > 0 { st.height } else { inner.h };
                    let y = match align {
                        Align::Center => inner.y + (inner.h - h) / 2,
                        Align::End => inner.y + inner.h - h,
                        _ => inner.y,
                    };
                    Rect::new(cursor, y, main_len, h)
                }
                Direction::Column => {
                    let w = if st.width > 0 { st.width } else { inner.w };
                    let x = match align {
                        Align::Center => inner.x + (inner.w - w) / 2,
                        Align::End => inner.x + inner.w - w,
                        _ => inner.x,
                    };
                    Rect::new(x, cursor, w, main_len)
                }
            };
            self.layout_node(child, rect);
            cursor += main_len + gap;
        }
    }

    /// Returns the topmost interactive widget index containing `(x, y)`.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.len)
            .rev()
            .find(|&i| self.nodes[i].action().is_some() && self.nodes[i].rect.contains(x, y))
    }
}
