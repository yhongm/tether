//! Tab 栏数据模型。

/// Tab 栏右侧按钮区的宽度（5 个按钮 × 40px）。
const BUTTON_AREA_WIDTH: f32 = 200.0;
/// 单个按钮宽度。
const BUTTON_WIDTH: f32 = 40.0;
/// 单个 Tab 内右侧 X 关闭按钮的宽度（高亮 hover 区域）。
pub const TAB_CLOSE_W: f32 = 18.0;
/// 单个 Tab 内右侧 X 与 tab 右边缘的间距。
pub const TAB_CLOSE_RIGHT_PAD: f32 = 4.0;

/// Tab 栏按钮动作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBarAction {
    NewTab,
    Settings,
    SshConnect,
    /// 打开文件传输面板（仅 SSH Tab 生效，其他 Tab 会弹 Toast 提示）。
    FileTransfer,
    CloseTab,
}

/// 按钮布局信息。
#[derive(Clone, Debug)]
pub struct ButtonLayout {
    pub action: TabBarAction,
    pub x: f32,
    pub w: f32,
}

/// Tab 种类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabKind {
    /// 终端会话，携带 session id
    Session(uuid::Uuid),
    /// 文件传输页，携带归属 session id（mock/local 为 None）
    FileTransfer(Option<uuid::Uuid>),
    /// Mermaid 图表预览页
    MermaidDiagram,
}

impl TabKind {
    pub fn is_file_transfer(&self) -> bool {
        matches!(self, TabKind::FileTransfer(_))
    }

    pub fn is_mermaid(&self) -> bool {
        matches!(self, TabKind::MermaidDiagram)
    }
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: usize,
    pub title: String,
    pub kind: TabKind,
}

#[derive(Clone, Debug)]
pub struct TabLayout {
    pub id: usize,
    pub x: f32,
    pub w: f32,
}

/// 单个 tab 上的 X 关闭按钮位置（相对 Tab 区域坐标）。
#[derive(Clone, Copy, Debug)]
pub struct TabCloseHit {
    pub tab_id: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub struct TabBar {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub height_px: f32,
    /// 右侧为无边框窗口控制按钮（最小化/最大化/关闭）预留的宽度（macOS 为 0）。
    pub window_controls_reserve: f32,
    next_id: usize,
}

impl TabBar {
    pub fn new(height_px: f32) -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            height_px,
            window_controls_reserve: 0.0,
            next_id: 1,
        }
    }

    pub fn add_tab(&mut self, title: &str) -> usize {
        self.add_tab_kind(title, TabKind::Session(uuid::Uuid::nil()))
    }

    /// 新增带种类的 tab，返回 id 并自动置为 active。
    pub fn add_tab_kind(&mut self, title: &str, kind: TabKind) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(Tab {
            id,
            title: title.to_string(),
            kind,
        });
        self.active = self.tabs.len() - 1;
        id
    }

    pub fn remove_tab(&mut self, id: usize) {
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.tabs.remove(pos);
            if self.tabs.is_empty() {
                self.active = 0;
            } else if self.active >= self.tabs.len() {
                self.active = self.tabs.len() - 1;
            }
        }
    }

    pub fn set_active(&mut self, id: usize) {
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.active = pos;
        }
    }

    /// 拖拽重排：将下标 `from` 的 Tab 移动到下标 `to`，并保持 `active` 指向原本激活的 Tab。
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }
        let active_id = self.active_id();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if let Some(aid) = active_id {
            self.set_active(aid);
        }
        true
    }

    /// 计算每个 Tab 的像素布局（右侧预留按钮区与可选窗口控制按钮区）。
    pub fn layout(&self, total_width: f32) -> Vec<TabLayout> {
        if self.tabs.is_empty() {
            return Vec::new();
        }
        let eff_w = (total_width - self.window_controls_reserve).max(0.0);
        let tab_area = (eff_w - BUTTON_AREA_WIDTH).max(0.0);
        let max_tab_w = 180.0;
        let tab_w = (tab_area / self.tabs.len() as f32).min(max_tab_w);
        self.tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| TabLayout {
                id: tab.id,
                x: i as f32 * tab_w,
                w: tab_w,
            })
            .collect()
    }

    /// 点击命中测试：返回被点击的 tab index。
    pub fn hit_test(&self, x: f32, total_width: f32) -> Option<usize> {
        let layouts = self.layout(total_width);
        for (i, lay) in layouts.iter().enumerate() {
            if x >= lay.x && x < lay.x + lay.w {
                return Some(i);
            }
        }
        None
    }

    /// 点击命中测试：返回被点击的"tab 内的 X 关闭按钮"。返回 tab id。
    /// 命中优先级：在 `hit_test` 之前调用，命中后跳过 tab 切换直接关闭。
    pub fn hit_test_close(&self, x: f32, y: f32, total_width: f32) -> Option<usize> {
        if y >= self.height_px {
            return None;
        }
        for lay in self.layout(total_width) {
            let close_x = lay.x + lay.w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W;
            if x >= close_x && x < close_x + TAB_CLOSE_W {
                return Some(lay.id);
            }
        }
        None
    }

    /// 右侧按钮区的布局（自动避开无边框窗口控制按钮区）。
    pub fn button_layouts(&self, total_width: f32) -> Vec<ButtonLayout> {
        let eff_w = (total_width - self.window_controls_reserve).max(0.0);
        let btn_area_x = (eff_w - BUTTON_AREA_WIDTH).max(0.0);
        vec![
            ButtonLayout {
                action: TabBarAction::NewTab,
                x: btn_area_x,
                w: BUTTON_WIDTH,
            },
            ButtonLayout {
                action: TabBarAction::Settings,
                x: btn_area_x + BUTTON_WIDTH,
                w: BUTTON_WIDTH,
            },
            ButtonLayout {
                action: TabBarAction::SshConnect,
                x: btn_area_x + BUTTON_WIDTH * 2.0,
                w: BUTTON_WIDTH,
            },
            ButtonLayout {
                action: TabBarAction::FileTransfer,
                x: btn_area_x + BUTTON_WIDTH * 3.0,
                w: BUTTON_WIDTH,
            },
            ButtonLayout {
                action: TabBarAction::CloseTab,
                x: btn_area_x + BUTTON_WIDTH * 4.0,
                w: BUTTON_WIDTH,
            },
        ]
    }

    /// 按钮区点击命中测试。
    pub fn hit_test_buttons(&self, x: f32, total_width: f32) -> Option<TabBarAction> {
        for btn in self.button_layouts(total_width) {
            if x >= btn.x && x < btn.x + btn.w {
                return Some(btn.action);
            }
        }
        None
    }

    pub fn active_id(&self) -> Option<usize> {
        self.tabs.get(self.active).map(|t| t.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab_bar_with(n: usize) -> TabBar {
        let mut bar = TabBar::new(36.0);
        for i in 0..n {
            bar.add_tab(&format!("Shell {}", i + 1));
        }
        bar
    }

    // ── 单独的 Tab X 关闭按钮 hit_test ──────────────────────────

    /// 默认 1024 宽 + 1 个 tab：X 在 tab 右上区域
    #[test]
    fn test_hit_test_close_finds_x_on_single_tab() {
        let bar = tab_bar_with(1);
        let layouts = bar.layout(1024.0);
        assert_eq!(layouts.len(), 1);
        // X 区域：tab 右边缘 - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W = 180 - 4 - 18 = 158
        let close_x_center = layouts[0].x + layouts[0].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        assert_eq!(
            bar.hit_test_close(close_x_center, 18.0, 1024.0),
            Some(layouts[0].id)
        );
    }

    /// 多个 tab 时 X 命中应区分不同 tab。
    /// 注：tab_w 被 max_tab_w=180 cap，所以 3 tabs 时每个 tab 实际宽 180（不是 288）。
    #[test]
    fn test_hit_test_close_distinguishes_tabs() {
        let bar = tab_bar_with(3);
        let layouts = bar.layout(1024.0);
        // tab_w = min((1024-160)/3, 180) = min(288, 180) = 180
        assert_eq!(layouts[0].w, 180.0);
        // 点 tab 0 的 X
        let close_0 = layouts[0].x + layouts[0].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        assert_eq!(
            bar.hit_test_close(close_0, 18.0, 1024.0),
            Some(layouts[0].id)
        );
        // 点 tab 1 的 X
        let close_1 = layouts[1].x + layouts[1].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        assert_eq!(
            bar.hit_test_close(close_1, 18.0, 1024.0),
            Some(layouts[1].id)
        );
        // 点 tab 2 的 X
        let close_2 = layouts[2].x + layouts[2].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        assert_eq!(
            bar.hit_test_close(close_2, 18.0, 1024.0),
            Some(layouts[2].id)
        );
    }

    /// X 区域左侧（标题区）应不命中关闭按钮（应让 hit_test 命中 tab 而不是 close）
    #[test]
    fn test_hit_test_close_misses_outside_close_region() {
        let bar = tab_bar_with(2);
        // 点 tab 标题区中央（远在 X 左边）
        let layouts = bar.layout(1024.0);
        let center_x = layouts[0].x + 30.0; // 标题区
        assert_eq!(
            bar.hit_test_close(center_x, 18.0, 1024.0),
            None,
            "clicking tab title area should not hit close button"
        );
    }

    /// Y 坐标在 tab 栏高度外应不命中
    #[test]
    fn test_hit_test_close_ignores_outside_y() {
        let bar = tab_bar_with(1);
        // X 坐标对但 Y 在 tab 栏外
        let layouts = bar.layout(1024.0);
        let close_x = layouts[0].x + layouts[0].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        assert_eq!(bar.hit_test_close(close_x, 100.0, 1024.0), None);
    }

    /// hit_test（tab 切换）仍正常工作，不受新 close 区域影响。
    /// 注：3 tabs 时每个 tab 被 cap 到 180 宽，所以 tab2 在 x=360-540 之间，
    /// 600 超出 tab 区域，落在 tab 与 button area 之间的空隙。
    #[test]
    fn test_hit_test_tab_still_works() {
        let bar = tab_bar_with(3);
        // 3 tabs × 180 = 540 宽
        assert_eq!(bar.hit_test(50.0, 1024.0), Some(0));
        assert_eq!(bar.hit_test(200.0, 1024.0), Some(1)); // tab1: 180-360
        assert_eq!(bar.hit_test(450.0, 1024.0), Some(2)); // tab2: 360-540
                                                          // x=600 在 [540, 864) 之间，无 tab 命中（落在 tab 与 button area 之间空隙）
        assert_eq!(bar.hit_test(600.0, 1024.0), None);
    }

    /// remove_tab 后 X 命中应不再返回被删的 tab
    #[test]
    fn test_close_after_remove() {
        let mut bar = tab_bar_with(3);
        let layouts = bar.layout(1024.0);
        let tab1_id = layouts[1].id;
        bar.remove_tab(tab1_id);
        let new_layouts = bar.layout(1024.0);
        assert_eq!(new_layouts.len(), 2);
        // 删 tab1 后 X 应指向 tab0 或 tab2（原 tab2）
        let close_1_pos =
            new_layouts[1].x + new_layouts[1].w - TAB_CLOSE_RIGHT_PAD - TAB_CLOSE_W / 2.0;
        let hit = bar.hit_test_close(close_1_pos, 18.0, 1024.0);
        assert!(hit.is_some());
        assert_ne!(hit, Some(tab1_id), "removed tab id must not be returned");
    }

    #[test]
    fn test_move_tab_updates_order_and_active_index() {
        let mut bar = tab_bar_with(3);
        let ids: Vec<usize> = bar.tabs.iter().map(|t| t.id).collect();
        bar.set_active(ids[0]);
        assert!(bar.move_tab(0, 2));
        let new_ids: Vec<usize> = bar.tabs.iter().map(|t| t.id).collect();
        assert_eq!(new_ids, vec![ids[1], ids[2], ids[0]]);
        assert_eq!(bar.active_id(), Some(ids[0]));
        assert_eq!(bar.active, 2);
        assert!(!bar.move_tab(1, 1));
        assert!(!bar.move_tab(0, 9));
    }

    #[test]
    fn test_move_tab_right_to_left_and_non_active() {
        let mut bar = tab_bar_with(3);
        let ids: Vec<usize> = bar.tabs.iter().map(|t| t.id).collect();
        bar.set_active(ids[1]);
        // 移动非激活 tab (2 -> 0)，active_id 必须仍是 ids[1]
        assert!(bar.move_tab(2, 0));
        let new_ids: Vec<usize> = bar.tabs.iter().map(|t| t.id).collect();
        assert_eq!(new_ids, vec![ids[2], ids[0], ids[1]]);
        assert_eq!(bar.active_id(), Some(ids[1]));
        assert_eq!(bar.active, 2);
    }

    #[test]
    fn test_window_controls_reserve_shifts_buttons_and_tabs() {
        let mut bar = tab_bar_with(2);
        bar.window_controls_reserve = 114.0;
        let btns = bar.button_layouts(1000.0);
        let last = btns.last().unwrap();
        assert!((last.x + last.w - (1000.0 - 114.0)).abs() < 0.01);
        assert!(bar.hit_test_buttons(950.0, 1000.0).is_none());
    }
}
