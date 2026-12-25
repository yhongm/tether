//! 分屏（Split Panes）二叉树布局引擎。
//!
//! 纯数据结构与几何计算，不依赖窗口或 GPU 状态。

use crate::widget::Rect;

/// 窗格唯一标识（与 Session / Tab 解耦）。
pub type PaneId = usize;

/// 分割方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDirection {
    /// 左右分割（左/右两栏并排）
    Vertical,
    /// 上下分割（上/下两行堆叠）
    Horizontal,
}

/// 布局后的叶子窗格矩形。
#[derive(Debug, Clone, Copy)]
pub struct PaneLayout {
    pub id: PaneId,
    pub rect: Rect,
}

/// 布局后的分割线矩形。
#[derive(Debug, Clone, Copy)]
pub struct DividerLayout {
    pub direction: SplitDirection,
    pub rect: Rect,
}

/// 二叉树节点。
#[derive(Debug, Clone)]
pub enum PaneNode {
    Leaf(PaneId),
    Split {
        direction: SplitDirection,
        /// 第一子窗格所占比例，范围 `(0.1, 0.9)`。
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}

/// 分屏树：管理所有叶子窗格、分割比例与当前焦点。
#[derive(Debug, Clone)]
pub struct PaneTree {
    root: PaneNode,
    focused: PaneId,
    /// 分割线像素厚度。
    pub divider_thickness: f32,
}

impl PaneTree {
    pub fn new(root_id: PaneId) -> Self {
        Self {
            root: PaneNode::Leaf(root_id),
            focused: root_id,
            divider_thickness: 2.0,
        }
    }

    pub fn focused(&self) -> PaneId {
        self.focused
    }

    pub fn set_focused(&mut self, id: PaneId) -> bool {
        if self.contains(id) {
            self.focused = id;
            true
        } else {
            false
        }
    }

    pub fn contains(&self, id: PaneId) -> bool {
        self.pane_ids().contains(&id)
    }

    /// 按 DFS 阅读顺序返回所有叶子窗格 ID。
    pub fn pane_ids(&self) -> Vec<PaneId> {
        let mut ids = Vec::new();
        collect_leaves(&self.root, &mut ids);
        ids
    }

    /// 将目标窗格沿指定方向一分为二，并把焦点切到新窗格。
    pub fn split(&mut self, target: PaneId, direction: SplitDirection, new_id: PaneId) -> bool {
        if split_node(&mut self.root, target, direction, new_id) {
            self.focused = new_id;
            true
        } else {
            false
        }
    }

    /// 关闭指定窗格并折叠父节点；如果是最后一个窗格则拒绝关闭并返回 `false`。
    pub fn close(&mut self, target: PaneId) -> bool {
        if matches!(self.root, PaneNode::Leaf(_)) {
            return false;
        }
        let closed = close_node(&mut self.root, target);
        if closed && self.focused == target {
            if let Some(&first) = self.pane_ids().first() {
                self.focused = first;
            }
        }
        closed
    }

    /// 循环切换焦点到下一个 / 上一个窗格。
    pub fn focus_step(&mut self, forward: bool) -> PaneId {
        let ids = self.pane_ids();
        if ids.is_empty() {
            return self.focused;
        }
        let idx = ids.iter().position(|&id| id == self.focused).unwrap_or(0);
        let next = if forward {
            (idx + 1) % ids.len()
        } else {
            (idx + ids.len() - 1) % ids.len()
        };
        self.focused = ids[next];
        self.focused
    }

    /// 计算所有叶子窗格与分割线的屏幕矩形。
    pub fn layout(&self, bounds: Rect) -> (Vec<PaneLayout>, Vec<DividerLayout>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        layout_node(
            &self.root,
            bounds,
            self.divider_thickness.max(0.0),
            &mut panes,
            &mut dividers,
        );
        (panes, dividers)
    }

    /// 命中测试：返回包含 `(x, y)` 的叶子窗格 ID。
    pub fn pane_at(&self, x: f32, y: f32, bounds: Rect) -> Option<PaneId> {
        let (panes, _) = self.layout(bounds);
        panes
            .into_iter()
            .find(|p| p.rect.contains(x, y))
            .map(|p| p.id)
    }
}

fn collect_leaves(node: &PaneNode, out: &mut Vec<PaneId>) {
    match node {
        PaneNode::Leaf(id) => out.push(*id),
        PaneNode::Split { first, second, .. } => {
            collect_leaves(first, out);
            collect_leaves(second, out);
        }
    }
}

fn split_node(
    node: &mut PaneNode,
    target: PaneId,
    direction: SplitDirection,
    new_id: PaneId,
) -> bool {
    match node {
        PaneNode::Leaf(id) if *id == target => {
            let old = *id;
            *node = PaneNode::Split {
                direction,
                ratio: 0.5,
                first: Box::new(PaneNode::Leaf(old)),
                second: Box::new(PaneNode::Leaf(new_id)),
            };
            true
        }
        PaneNode::Leaf(_) => false,
        PaneNode::Split { first, second, .. } => {
            split_node(first, target, direction, new_id)
                || split_node(second, target, direction, new_id)
        }
    }
}

fn close_node(node: &mut PaneNode, target: PaneId) -> bool {
    let replace_with: Option<PaneNode> = match node {
        PaneNode::Leaf(_) => return false,
        PaneNode::Split { first, second, .. } => {
            if matches!(**first, PaneNode::Leaf(id) if id == target) {
                Some((**second).clone())
            } else if matches!(**second, PaneNode::Leaf(id) if id == target) {
                Some((**first).clone())
            } else {
                return close_node(first, target) || close_node(second, target);
            }
        }
    };
    if let Some(survivor) = replace_with {
        *node = survivor;
        true
    } else {
        false
    }
}

fn layout_node(
    node: &PaneNode,
    bounds: Rect,
    thickness: f32,
    panes: &mut Vec<PaneLayout>,
    dividers: &mut Vec<DividerLayout>,
) {
    match node {
        PaneNode::Leaf(id) => {
            panes.push(PaneLayout {
                id: *id,
                rect: bounds,
            });
        }
        PaneNode::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            let r = ratio.clamp(0.1, 0.9);
            match direction {
                SplitDirection::Vertical => {
                    let avail_w = (bounds.w - thickness).max(0.0);
                    let w1 = (avail_w * r).floor();
                    let w2 = (avail_w - w1).max(0.0);
                    dividers.push(DividerLayout {
                        direction: *direction,
                        rect: Rect::new(bounds.x + w1, bounds.y, thickness, bounds.h),
                    });
                    layout_node(
                        first,
                        Rect::new(bounds.x, bounds.y, w1, bounds.h),
                        thickness,
                        panes,
                        dividers,
                    );
                    layout_node(
                        second,
                        Rect::new(bounds.x + w1 + thickness, bounds.y, w2, bounds.h),
                        thickness,
                        panes,
                        dividers,
                    );
                }
                SplitDirection::Horizontal => {
                    let avail_h = (bounds.h - thickness).max(0.0);
                    let h1 = (avail_h * r).floor();
                    let h2 = (avail_h - h1).max(0.0);
                    dividers.push(DividerLayout {
                        direction: *direction,
                        rect: Rect::new(bounds.x, bounds.y + h1, bounds.w, thickness),
                    });
                    layout_node(
                        first,
                        Rect::new(bounds.x, bounds.y, bounds.w, h1),
                        thickness,
                        panes,
                        dividers,
                    );
                    layout_node(
                        second,
                        Rect::new(bounds.x, bounds.y + h1 + thickness, bounds.w, h2),
                        thickness,
                        panes,
                        dividers,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_pane_layout_and_cannot_close_last() {
        let mut tree = PaneTree::new(1);
        let bounds = Rect::new(0.0, 36.0, 800.0, 564.0);
        let (panes, dividers) = tree.layout(bounds);
        assert_eq!(panes.len(), 1);
        assert_eq!(panes[0].id, 1);
        assert!(dividers.is_empty());
        assert!(!tree.close(1));
    }

    #[test]
    fn vertical_and_horizontal_nested_split() {
        let mut tree = PaneTree::new(1);
        assert!(tree.split(1, SplitDirection::Vertical, 2));
        assert_eq!(tree.focused(), 2);
        assert!(tree.split(2, SplitDirection::Horizontal, 3));
        assert_eq!(tree.pane_ids(), vec![1, 2, 3]);

        let bounds = Rect::new(0.0, 0.0, 802.0, 602.0);
        let (panes, dividers) = tree.layout(bounds);
        assert_eq!(panes.len(), 3);
        assert_eq!(dividers.len(), 2);
        assert_eq!(tree.pane_at(100.0, 100.0, bounds), Some(1));
        assert_eq!(tree.pane_at(500.0, 100.0, bounds), Some(2));
        assert_eq!(tree.pane_at(500.0, 500.0, bounds), Some(3));
    }

    #[test]
    fn close_collapses_parent_and_focus_steps() {
        let mut tree = PaneTree::new(1);
        tree.split(1, SplitDirection::Vertical, 2);
        assert_eq!(tree.focus_step(true), 1);
        assert_eq!(tree.focus_step(false), 2);
        assert!(tree.close(2));
        assert_eq!(tree.pane_ids(), vec![1]);
        assert_eq!(tree.focused(), 1);
    }
}
