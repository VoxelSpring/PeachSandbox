//! Inventory presentation uses the same five saved materials as world editing.
use crate::{
    inventory::{CAPACITY, Inventory, KINDS, NAMES},
    mining,
};
use peach_client::ui::{Widget, WidgetIcon};

pub(crate) const SLOT_IDS: [&str; KINDS] = ["stone", "soil", "grass", "wood", "leaves"];
pub(crate) const BAG_IDS: [&str; KINDS] = [
    "bag-stone",
    "bag-soil",
    "bag-grass",
    "bag-wood",
    "bag-leaves",
];
pub(crate) const HELD_ID: &str = "held-material";

const USES: [&str; KINDS] = [
    "铺设小路，搭建石墙与营地基础",
    "填平地面，垫高或修整地形",
    "补回草地，装点营地与庭院",
    "搭建木屋，可沿表面横放或竖放",
    "修补树冠，搭建绿篱与植物装饰",
];

fn icon(index: usize) -> WidgetIcon {
    let [top, left, right] = match index {
        0 => [[173, 188, 191], [126, 148, 156], [99, 122, 132]],
        1 => [[184, 137, 96], [147, 103, 70], [117, 79, 54]],
        2 => [[137, 183, 91], [146, 109, 72], [114, 85, 56]],
        3 => [[216, 177, 113], [164, 115, 71], [125, 84, 53]],
        _ => [[117, 170, 99], [73, 129, 82], [49, 99, 66]],
    };
    WidgetIcon::Cube { top, left, right }
}

pub(crate) fn selection(id: &str) -> Option<usize> {
    SLOT_IDS
        .iter()
        .position(|slot| *slot == id)
        .or_else(|| BAG_IDS.iter().position(|slot| *slot == id))
}

pub(crate) fn hotbar(widgets: &mut Vec<Widget>, inventory: &Inventory) {
    for (index, id) in SLOT_IDS.iter().enumerate() {
        widgets.push(
            Widget::button(id, NAMES[index])
                .icon(icon(index))
                .detail(inventory.counts[index].to_string())
                .selected(inventory.selected == index)
                .muted(inventory.counts[index] == 0)
                .place([0.5, 1.], [(index as f32 - 2.) * 96., -12.], [88., 72.]),
        );
    }
}

pub(crate) fn touch_hotbar(widgets: &mut Vec<Widget>, inventory: &Inventory) {
    let selected = inventory.selected;
    widgets.push(
        Widget::button(HELD_ID, NAMES[selected])
            .icon(icon(selected))
            .detail(format!("{} · 选材", inventory.counts[selected]))
            .selected(true)
            .muted(inventory.counts[selected] == 0)
            .place([0.5, 1.], [0., -12.], [160., 56.]),
    );
}

pub(crate) fn backpack(
    widgets: &mut Vec<Widget>,
    inventory: &Inventory,
    mined: u64,
    placed: u64,
    touch: bool,
) {
    let total: u32 = inventory.counts.iter().map(|count| u32::from(*count)).sum();
    let kinds = inventory.counts.iter().filter(|count| **count != 0).count();
    widgets.push(
        Widget::label(
            "inventory",
            format!("携带 {kinds} / {KINDS} 种 · 共 {total} 件\n每种最多 {CAPACITY} 件"),
        )
        .place([0.5, 0.], [112., 68.], [224., 48.]),
    );
    for (index, id) in BAG_IDS.iter().enumerate() {
        widgets.push(
            Widget::button(id, NAMES[index])
                .icon(icon(index))
                .detail(format!("{} / {CAPACITY}", inventory.counts[index]))
                .selected(inventory.selected == index)
                .muted(inventory.counts[index] == 0)
                .place([0.5, 0.], [-128., 68. + index as f32 * 52.], [192., 48.]),
        );
    }
    let selected = inventory.selected;
    let count = inventory.counts[selected];
    let seconds = mining::duration(inventory.block()) as f32 / 60.;
    widgets.push(
        Widget::label(
            "inventory-detail",
            format!("手中材料 · {}\n持续挖掘 {seconds:.1} 秒", NAMES[selected]),
        )
        .place([0.5, 0.], [112., 124.], [224., 48.]),
    );
    widgets.push(Widget::label("inventory-use", USES[selected]).place(
        [0.5, 0.],
        [112., 180.],
        [224., 48.],
    ));
    let availability = match count {
        0 => "库存为零 · 暂不能放置\n靠近地面物品可拾取".to_owned(),
        CAPACITY => "库存已满 · 地面物品保留\n放置材料后可继续拾取".to_owned(),
        _ => format!("现有 {count} 件 · 放置消耗 1 件\n采集 {mined} 次 · 建造 {placed} 次"),
    };
    widgets.push(Widget::label("inventory-availability", availability).place(
        [0.5, 0.],
        [112., 236.],
        [224., 48.],
    ));
    widgets.push(
        Widget::label(
            "inventory-help",
            if touch {
                "轻触材料切换\n点右上方返回"
            } else {
                "点击材料切换\nQ 轮换 · R 返回"
            },
        )
        .place([0.5, 0.], [68., 292.], [136., 48.]),
    );
}
