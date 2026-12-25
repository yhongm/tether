//! 轻量声明式 Flexbox 布局引擎（类 Yoga 模式，零外部依赖）。
//!
//! 通过 `FlexNode::row()` / `FlexNode::col()` 声明容器方向、内边距、间距与子项尺寸策略
//! （`Fixed` / `Grow`），由 `solve(container)` 统一求解像素坐标 `Rect`，从根本上消除
//! 手写 `y += h + gap` 导致的面板错位与重叠。

use std::collections::HashMap;

use crate::widget::Rect;

/// 主轴方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Row,
    Column,
}

/// 交叉轴对齐方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// 尺寸分配策略。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SizeSpec {
    /// 固定像素尺寸。
    Fixed(f32),
    /// 按权重分配剩余空间（最小 0）。
    Grow(f32),
}

/// 四周内边距。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Padding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Padding {
    pub const fn zero() -> Self {
        Self {
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
            left: 0.0,
        }
    }

    pub const fn all(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    pub const fn xy(x: f32, y: f32) -> Self {
        Self {
            top: y,
            right: x,
            bottom: y,
            left: x,
        }
    }

    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }
}

/// 布局节点子项。
enum FlexChild {
    Slot {
        id: usize,
        main: SizeSpec,
        cross: Option<f32>,
    },
    Node {
        node: FlexNode,
        main: SizeSpec,
        cross: Option<f32>,
    },
    Spacer {
        main: SizeSpec,
    },
}

/// 声明式 Flexbox 容器节点。
pub struct FlexNode {
    direction: Direction,
    gap: f32,
    padding: Padding,
    align: Align,
    slot_id: Option<usize>,
    children: Vec<FlexChild>,
}

impl FlexNode {
    pub fn row() -> Self {
        Self::new(Direction::Row)
    }

    pub fn col() -> Self {
        Self::new(Direction::Column)
    }

    pub fn new(direction: Direction) -> Self {
        Self {
            direction,
            gap: 0.0,
            padding: Padding::zero(),
            align: Align::Stretch,
            slot_id: None,
            children: Vec::new(),
        }
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.max(0.0);
        self
    }

    pub fn padding(mut self, padding: Padding) -> Self {
        self.padding = padding;
        self
    }

    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// 为当前容器本身绑定一个槽位 ID（求解后可读取该容器自身边界）。
    pub fn id(mut self, slot_id: usize) -> Self {
        self.slot_id = Some(slot_id);
        self
    }

    /// 添加一个叶子槽位。`cross = None` 时按容器 `align` / 满宽处理。
    pub fn slot(mut self, id: usize, main: SizeSpec) -> Self {
        self.children.push(FlexChild::Slot {
            id,
            main,
            cross: None,
        });
        self
    }

    /// 添加一个带固定交叉轴尺寸的叶子槽位。
    pub fn slot_sized(mut self, id: usize, main: SizeSpec, cross: f32) -> Self {
        self.children.push(FlexChild::Slot {
            id,
            main,
            cross: Some(cross),
        });
        self
    }

    /// 添加嵌套子容器。
    pub fn child(mut self, node: FlexNode, main: SizeSpec) -> Self {
        self.children.push(FlexChild::Node {
            node,
            main,
            cross: None,
        });
        self
    }

    /// 添加带固定交叉轴尺寸的嵌套子容器。
    pub fn child_sized(mut self, node: FlexNode, main: SizeSpec, cross: f32) -> Self {
        self.children.push(FlexChild::Node {
            node,
            main,
            cross: Some(cross),
        });
        self
    }

    /// 添加弹性或固定留白。
    pub fn spacer(mut self, main: SizeSpec) -> Self {
        self.children.push(FlexChild::Spacer { main });
        self
    }

    /// 在给定外框 `bounds` 内求解整个布局树。
    pub fn solve(&self, bounds: Rect) -> LayoutResult {
        let mut rects = HashMap::new();
        self.solve_into(bounds, &mut rects);
        LayoutResult { rects }
    }

    fn solve_into(&self, bounds: Rect, out: &mut HashMap<usize, Rect>) {
        if let Some(id) = self.slot_id {
            out.insert(id, bounds);
        }
        if self.children.is_empty() {
            return;
        }

        let inner_x = bounds.x + self.padding.left;
        let inner_y = bounds.y + self.padding.top;
        let inner_w = (bounds.w - self.padding.left - self.padding.right).max(0.0);
        let inner_h = (bounds.h - self.padding.top - self.padding.bottom).max(0.0);

        let (main_avail, cross_avail) = match self.direction {
            Direction::Row => (inner_w, inner_h),
            Direction::Column => (inner_h, inner_w),
        };

        let total_gaps = self.gap * (self.children.len().saturating_sub(1) as f32);
        let mut fixed_sum = 0.0_f32;
        let mut grow_sum = 0.0_f32;

        for child in &self.children {
            let spec = match child {
                FlexChild::Slot { main, .. }
                | FlexChild::Node { main, .. }
                | FlexChild::Spacer { main } => *main,
            };
            match spec {
                SizeSpec::Fixed(v) => fixed_sum += v.max(0.0),
                SizeSpec::Grow(w) => grow_sum += w.max(0.0),
            }
        }

        let remaining = (main_avail - fixed_sum - total_gaps).max(0.0);
        let mut cursor = match self.direction {
            Direction::Row => inner_x,
            Direction::Column => inner_y,
        };

        for child in &self.children {
            let (spec, cross_opt) = match child {
                FlexChild::Slot { main, cross, .. } | FlexChild::Node { main, cross, .. } => {
                    (*main, *cross)
                }
                FlexChild::Spacer { main } => (*main, None),
            };

            let main_size = match spec {
                SizeSpec::Fixed(v) => v.max(0.0),
                SizeSpec::Grow(w) => {
                    if grow_sum > 0.0 {
                        remaining * (w.max(0.0) / grow_sum)
                    } else {
                        0.0
                    }
                }
            };

            let cross_size = match (cross_opt, self.align) {
                (Some(c), _) => c.min(cross_avail).max(0.0),
                (None, _) => cross_avail,
            };

            let cross_offset = match self.align {
                Align::Start | Align::Stretch => 0.0,
                Align::Center => ((cross_avail - cross_size) * 0.5).max(0.0),
                Align::End => (cross_avail - cross_size).max(0.0),
            };

            let child_rect = match self.direction {
                Direction::Row => Rect::new(cursor, inner_y + cross_offset, main_size, cross_size),
                Direction::Column => {
                    Rect::new(inner_x + cross_offset, cursor, cross_size, main_size)
                }
            };

            match child {
                FlexChild::Slot { id, .. } => {
                    out.insert(*id, child_rect);
                }
                FlexChild::Node { node, .. } => {
                    node.solve_into(child_rect, out);
                }
                FlexChild::Spacer { .. } => {}
            }

            cursor += main_size + self.gap;
        }
    }
}

/// 布局求解结果。
#[derive(Debug, Clone)]
pub struct LayoutResult {
    rects: HashMap<usize, Rect>,
}

impl LayoutResult {
    /// 获取槽位对应的 `Rect`（若不存在返回零矩形）。
    pub fn get(&self, id: usize) -> Rect {
        self.rects
            .get(&id)
            .copied()
            .unwrap_or_else(|| Rect::new(0.0, 0.0, 0.0, 0.0))
    }

    pub fn contains_slot(&self, id: usize) -> bool {
        self.rects.contains_key(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_distributes_fixed_and_grow_with_gap_and_padding() {
        let res = FlexNode::row()
            .padding(Padding::all(10.0))
            .gap(10.0)
            .slot(0, SizeSpec::Fixed(80.0))
            .slot(1, SizeSpec::Grow(1.0))
            .slot(2, SizeSpec::Grow(2.0))
            .solve(Rect::new(0.0, 0.0, 400.0, 60.0));

        // 可用宽 = 400 - 20(padding) - 20(2*gap) - 80(fixed) = 280 -> wait 1:2? 280/3
        let r0 = res.get(0);
        let r1 = res.get(1);
        let r2 = res.get(2);
        assert!((r0.x - 10.0).abs() < 1e-3);
        assert!((r0.w - 80.0).abs() < 1e-3);
        assert!((r0.h - 40.0).abs() < 1e-3);
        assert!((r1.x - 100.0).abs() < 1e-3);
        assert!((r2.w - r1.w * 2.0).abs() < 1e-2);
        assert!((r2.x + r2.w - 390.0).abs() < 1e-2);
    }

    #[test]
    fn nested_column_and_row_alignment() {
        let tree = FlexNode::col()
            .padding(Padding::all(16.0))
            .gap(8.0)
            .slot(1, SizeSpec::Fixed(32.0))
            .child(
                FlexNode::row()
                    .gap(12.0)
                    .align(Align::Center)
                    .slot_sized(2, SizeSpec::Fixed(100.0), 24.0)
                    .spacer(SizeSpec::Grow(1.0))
                    .slot_sized(3, SizeSpec::Fixed(80.0), 28.0),
                SizeSpec::Grow(1.0),
            );

        let res = tree.solve(Rect::new(100.0, 50.0, 400.0, 200.0));
        let header = res.get(1);
        let left = res.get(2);
        let right = res.get(3);

        assert!((header.x - 116.0).abs() < 1e-3);
        assert!((header.y - 66.0).abs() < 1e-3);
        assert!((header.w - 368.0).abs() < 1e-3);
        // right 贴右侧 padding (100+400-16 = 484)
        assert!((right.x + right.w - 484.0).abs() < 1e-3);
        // left 垂直居中于剩余高度 (y: 106..234, center = 170)
        assert!((left.y + left.h * 0.5 - 170.0).abs() < 1e-2);
    }

    #[test]
    fn small_container_clamps_grow_to_zero_without_negative_sizes() {
        let res = FlexNode::col()
            .padding(Padding::all(20.0))
            .gap(10.0)
            .slot(0, SizeSpec::Fixed(100.0))
            .slot(1, SizeSpec::Grow(1.0))
            .solve(Rect::new(0.0, 0.0, 100.0, 80.0));

        assert_eq!(res.get(1).h, 0.0);
        assert!(res.get(0).w >= 0.0);
    }
}
