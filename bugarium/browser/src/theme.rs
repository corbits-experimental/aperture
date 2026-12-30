//! Workbench's type and surface roles, adapted to Bugarium's pinned Rune.
use rune::{Color, Cx, El, Family, TextStyle, oklch};

pub const XS: f32 = 4.;
pub const S: f32 = 8.;
pub const M: f32 = 12.;
pub const L: f32 = 16.;
pub const XXL: f32 = 32.;
pub const PAGE: f32 = 760.;
pub const CONTROL: f32 = 6.;
pub const PANEL: f32 = 10.;
pub const ICON: f32 = 16.;
// Lucide 1.96.0, see lucide/LICENSE.
macro_rules! lucide {
    ($($name:ident: $file:literal,)*) => {$(
        pub static $name:rune::Icon=rune::Icon::svg(concat!("lucide-",$file),include_str!(concat!("lucide/",$file,".svg")));
    )*};
}
lucide! {
    SIDEBAR:"panel-left",
    FILTER:"funnel", EXTERNAL:"external-link",
    BUG:"bug",
    SEARCH:"search", CLOSE:"x", REPO:"book-marked", TAG:"tag",
    COMMIT:"git-commit-horizontal", PR:"git-pull-request", ISSUE:"circle-dot",
    FILE:"file-code", LINK:"link", RIGHT:"arrow-right",
}

pub static GITHUB: rune::Icon = rune::Icon::svg("github", include_str!("github.svg"));

pub fn github_mark() -> El {
    thread_local! {
        static MARK: rune::Pixels = rune::Pixels::from_rgba(64, 64, include_bytes!("../art/paint/github.rgba").to_vec());
    }
    MARK.with(|pixels| rune::el().size(18., 18.).pixels(pixels))
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub floor: Color,
    pub page: Color,
    pub inset: Color,
    pub control: Color,
    pub selected: Color,
    pub hover: Color,
    pub pressed: Color,
    pub ink: Color,
    pub muted: Color,
    pub link: Color,
    pub title: TextStyle,
    pub heading: TextStyle,
    pub body: TextStyle,
    pub small: TextStyle,
    pub content: TextStyle,
    pub code: TextStyle,
    contrast: bool,
    dark: bool,
}

impl Theme {
    pub fn of<T>(cx: &Cx<T>) -> Self {
        let dark = cx.system_dark();
        let contrast = cx.system_increased_contrast();
        let scale = cx.system_text_scale().max(1.);
        let grey = |l| oklch(l, 0., 0.);
        let [floor, inset, page, control, selected, pressed] = if dark {
            [0.15, 0.175, 0.205, 0.25, 0.25, 0.37]
        } else {
            [0.955, 0.968, 0.988, 0.997, 0.92, 0.92]
        }
        .map(grey);
        let (ink, muted, light, chroma) = match (dark, contrast) {
            (false, false) => (0.25, 0.51, 0.488, 0.198),
            (true, false) => (0.96, 0.74, 0.79, 0.132),
            (false, true) => (0.18, 0.345, 0.36, 0.121),
            (true, true) => (0.98, 0.89, 0.885, 0.0704),
        };
        let font = |size, weight, line| TextStyle {
            family: Family::Named(r#""System Font", ui-sans-serif, system-ui, sans-serif"#),
            ..TextStyle::new(size * scale, weight).lh(line * scale)
        };
        Self {
            floor,
            inset,
            page,
            control,
            selected,
            pressed,
            hover: floor.mix(selected, 0.5),
            ink: grey(ink),
            muted: grey(muted),
            link: oklch(light, chroma, 262.),
            title: font(24., 600., 32.),
            heading: font(16., 500., 24.),
            body: font(14., 400., 20.),
            small: font(12., 400., 16.),
            content: font(15., 400., 24.),
            code: TextStyle::new(13. * scale, 400.).mono().lh(20. * scale),
            contrast,
            dark,
        }
    }
    pub fn meter_bar(self, index: usize, active: bool) -> El {
        if !active {
            return rune::el().fill(self.muted.alpha(0.23));
        }
        let light = match (self.dark, self.contrast) {
            (true, true) => 0.86,
            (true, false) => 0.75,
            (false, true) => 0.46,
            (false, false) => 0.61,
        };
        let hue = 293. - index as f32 * 31.;
        rune::el().gradient(
            oklch(light + 0.05, 0.15, hue - 9.),
            oklch(light, 0.16, hue + 9.),
        )
    }
    pub fn active_segment(self, tab: El) -> El {
        let fill = if self.dark {
            self.pressed
        } else {
            self.control
        };
        self.raised(tab.fill(fill))
    }
    pub fn canvas(self, el: El) -> El {
        if self.contrast {
            return el.outline(1., 0., self.muted);
        }
        el.shadow(
            2.,
            10.,
            Color::BLACK.alpha(if self.dark { 0.32 } else { 0.10 }),
        )
    }
    pub fn raised(self, el: El) -> El {
        if self.contrast {
            el.outline(1., 0., self.muted)
        } else {
            el.shadow(
                1.,
                3.,
                Color::BLACK.alpha(if self.dark { 0.21 } else { 0.07 }),
            )
        }
    }
    pub fn choice(self, el: El, active: bool) -> El {
        let el = el
            .radius(CONTROL)
            .focus_ring(2., 0., self.link)
            .fill(if active { self.selected } else { self.floor })
            .hover_fill(if active { self.selected } else { self.hover })
            .press_fill(self.pressed);
        if active && self.contrast {
            el.outline(1., -1., self.ink)
        } else {
            el
        }
    }
}
