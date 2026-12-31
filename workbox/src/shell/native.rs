const LEGACY_TABS: [Tab; 8] = [
    Tab::Bins,
    Tab::Scad,
    Tab::Layout,
    Tab::Baseplates,
    Tab::Labels,
    Tab::Cases,
    Tab::Cuts,
    Tab::Queue,
];
const LEGACY_APPS: [App; 8] = [
    App {
        name: "Bins",
        description: "Design Gridfinity and HF storage bins",
        icon: Icon::Box,
        color: Color32::from_rgb(102, 221, 179),
    },
    chrome::SCAD,
    App {
        name: "Layout",
        description: "Arrange bins in a drawer or case",
        icon: Icon::SquareSplitHorizontal,
        color: Color32::from_rgb(134, 200, 255),
    },
    App {
        name: "Baseplates",
        description: "Divide a GridClick base into printable tiles",
        icon: Icon::Shapes,
        color: Color32::from_rgb(160, 220, 152),
    },
    App {
        name: "Labels",
        description: "Create labels, sockets and test pieces",
        icon: Icon::FileText,
        color: Color32::from_rgb(255, 211, 110),
    },
    App {
        name: "Cases",
        description: "Build a rugged case with a fitted interior",
        icon: Icon::FileBox,
        color: Color32::from_rgb(192, 167, 253),
    },
    App {
        name: "Cut optimizer",
        description: "Plan linear and panel cuts in one project",
        icon: Icon::Ruler,
        color: Color32::from_rgb(255, 168, 114),
    },
    App {
        name: "Print queue",
        description: "Arrange parts on plates and export 3MF",
        icon: Icon::PrinterCheck,
        color: Color32::from_rgb(255, 184, 186),
    },
];
pub const SCAD_MODELS: App = App {
    name: "SCAD models",
    description: "Customize a local or GitHub SCAD model",
    icon: Icon::SlidersHorizontal,
    color: Color32::from_rgb(114, 213, 208),
};
const SBC: App = App {
    name: "SBC cases",
    description: "Fit an enclosure to a single-board computer",
    icon: Icon::SquareRoundCorner,
    color: Color32::from_rgb(240, 161, 199),
};
const HOME: App = App {
    name: "Builder",
    description: "Browse models or open a project",
    ..LEGACY_APPS[3]
};
const PRIMARY: [Tab; 7] = [
    Tab::Scad,
    Tab::Gallery,
    Tab::Bins,
    Tab::Cases,
    Tab::Sbc,
    Tab::Layout,
    Tab::Labels,
];
const PLANNER: App = App {
    name: "Planner",
    description: "Arrange bins and size a drawer baseplate",
    ..LEGACY_APPS[2]
};
const PILOT: bool = cfg!(feature = "customizer");
pub fn model(tab: Tab) -> App {
    if tab == Tab::Sbc {
        return SBC;
    }
    LEGACY_APPS[LEGACY_TABS.iter().position(|&t| t == tab).unwrap()]
}
pub fn app(tab: Tab) -> App {
    if tab == Tab::Home {
        return HOME;
    }
    if PILOT {
        match tab {
            Tab::Document | Tab::Gallery => return SCAD_MODELS,
            Tab::Layout | Tab::Baseplates => return PLANNER,
            _ => {}
        }
    }
    model(tab)
}
fn tabs() -> &'static [Tab] {
    if PILOT { &PRIMARY } else { &LEGACY_TABS }
}
pub fn host(mark: egui::TextureId) -> Host<'static> {
    Host {
        thumbnail: Some(crate::home::workspace_art),
        mark,
        navigation: PILOT.then_some(navigation::bar),
        apps: if PILOT { &[] } else { &LEGACY_APPS },
        utilities: &[],
        version: env!("CARGO_PKG_VERSION"),
    }
}
pub fn switch(ctx: &egui::Context) -> Option<Tab> {
    if let Some(tab) = ctx.data_mut(|d| {
        d.remove_temp::<Option<Tab>>(egui::Id::unique("destination"))
            .flatten()
    }) {
        return Some(tab);
    }
    let name = chrome::take_switch(ctx)?;
    tabs().iter().copied().find(|&tab| app(tab).name == name)
}
pub fn tools(ui: &mut Ui, mark: egui::TextureId, tab: Tab, actions: impl FnOnce(&mut Ui)) {
    chrome::toolbar(ui, &host(mark), app(tab), actions)
}
