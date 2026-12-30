//! Decorative layers only. Rune animates the cached sprites without re-querying the catalog.
use crate::{State, theme::*};
use rune::{Beat as B, Cx, El, Pixels, Sequence, col, el, row, text};

const ENTRY: f64 = 0.46;
const TURN: f64 = 0.085;
const EXIT: f64 = 0.42;

type Rect = [f32; 4];

// Slots lie in the gutters, outside the controls' text and hit regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Perch {
    Search,
    Repository,
    Tag,
    Count,
    List,
    Top,
    Corner,
    Foot,
    Margin,
}
use Perch::*;
const SPOTS: [Perch; 9] = [
    Search, Repository, Tag, Count, List, Top, Corner, Foot, Margin,
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    Rest,
    Turn,
    Escape,
}

#[derive(Clone, Copy)]
struct Visitor {
    arrived: f64,
    crawl_offset: f32,
    species: usize,
    spot: Perch,
    phase: Phase,
    until: f64,
    hop: Option<f64>,
    mirrored: bool,
}

pub struct Flock {
    pub bounds: Rect,
    pub filters: [Rect; 2],
    pub search: Rect,
    pub count: Rect,
    pub page: Rect,
    visitors: [Option<Visitor>; 2],
    offsets: [rune::Live<[f32; 2]>; 2],
    next: f64,
    seed: u32,
    flying: bool,
}

impl Default for Flock {
    fn default() -> Self {
        Self {
            bounds: [0.; 4],
            filters: [[0.; 4]; 2],
            search: [0.; 4],
            count: [0.; 4],
            page: [0.; 4],
            visitors: [None; 2],
            offsets: std::array::from_fn(|_| rune::Live::new([0., 0.])),
            next: 0.,
            seed: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x8c51f3ab, |d| d.subsec_nanos()),
            flying: false,
        }
    }
}

impl Flock {
    fn point(&self, spot: Perch) -> Option<[f32; 2]> {
        let [x, y, w, h] = self.bounds;
        let [left, top, width, height] = self.page;
        let [sx, sy, sw, sh] = self.search;
        let [rx, ry, rw, rh] = self.filters[0];
        let [tx, ty, tw, th] = self.filters[1];
        if left - x < 40. && matches!(spot, Count | List) {
            return None;
        }
        if width < 110. || height < 130. || sw == 0. || th == 0. {
            return None;
        }
        let [a, b] = match spot {
            Search => [sx + sw - 134., sy + sh - 5.],
            Repository => [rx + rw / 2. - 12., ry + rh - 5.],
            Tag => [tx + tw / 2. - 12., ty + th - 5.],
            Count => [self.count[0] + self.count[2] - 28., self.count[1] + 4.],
            List => [left - 19., top + height - 68.],
            Top => [left + width * 0.24, top - 2.],
            Corner => [left + width - 54., top - 2.],
            Foot => [left + width - 22., top + height - 32.],
            Margin => [left + width - 22., top + height * 0.44],
        };
        (a >= x && a + 24. <= x + w && b >= y && b + 22. <= y + h).then_some([a - x, b - y])
    }

    pub(crate) fn random(&mut self) -> usize {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.seed >> 8) as usize
    }

    pub fn reset(&mut self) {
        self.visitors = [None; 2];
        self.next = 0.;
    }

    fn visit(&mut self, now: f64) {
        let first = self.next == 0.;
        let ground = if first { 4 } else { 4 + self.random() % 4 };
        let guest = |species, spot, duration| {
            Some(Visitor {
                arrived: now,
                crawl_offset: 0.,
                species,
                spot,
                phase: Phase::Rest,
                until: now + duration,
                hop: None,
                mirrored: false,
            })
        };
        if first || !self.random().is_multiple_of(3) {
            self.visitors[0] = guest(
                ground,
                if ground == 5 { Count } else { Search },
                6. + (self.random() % 6) as f64,
            );
        }
        if self.visitors[0].is_none() || self.random().is_multiple_of(2) {
            let mut flyer =
                guest(self.random() % 4, Corner, 8. + (self.random() % 5) as f64).unwrap();
            flyer.hop = Some(now + 3.5);
            self.relocate(&mut flyer);
            self.visitors[1] = Some(flyer);
        }
        self.next = f64::INFINITY;
    }

    fn relocate(&mut self, v: &mut Visitor) {
        let start = self.random() % SPOTS.len();
        for &spot in SPOTS.iter().cycle().skip(start).take(SPOTS.len()) {
            let Some([a, b]) = self.point(spot) else {
                continue;
            };
            if spot == v.spot || self.visitors[0].is_some_and(|other| other.spot == spot) {
                continue;
            }
            let [x, y] = self.point(v.spot).unwrap_or([0., 0.]);
            if (a - x).hypot(b - y) < 52. {
                continue;
            }
            v.mirrored = (a > x) != matches!(v.species, 1 | 2);
            v.spot = spot;
            break;
        }
    }

    // Travel beyond the window before removal. Pick the closest side for
    // crawlers, the top or bottom for spiders, and the nearest edge for flyers.
    fn edge(&self, v: Visitor) -> [f32; 2] {
        let [x, y] = self.point(v.spot).unwrap_or_default();
        let [_, _, w, h] = self.bounds;
        let dx = if x < w * 0.5 { -x - 140. } else { w - x + 64. };
        let dy = if y < h * 0.5 { -y - 70. } else { h - y + 70. };
        if v.species == 5 || (v.species < 4 && dy.abs() < dx.abs()) {
            [0., dy]
        } else {
            [dx, 0.]
        }
    }

    fn move_visitors(&self, now: f64) -> bool {
        let mut moving = false;
        for (i, v) in self.visitors.iter().enumerate() {
            let Some(v) = v else { continue };
            let (t, entering) = match v.phase {
                Phase::Turn => {
                    // A quick recoil away from the exit before pushing off.
                    let [dx, dy] = self.edge(*v);
                    let t = ((v.until - now) / TURN).clamp(0., 1.) as f32;
                    let pull = -3. * (t * std::f32::consts::PI).sin() / dx.hypot(dy);
                    self.offsets[i].set([pull * dx, pull * dy]);
                    moving = true;
                    continue;
                }
                Phase::Escape => (1. - (v.until - now) / EXIT, false),
                Phase::Rest if now - v.arrived < ENTRY => (1. - (now - v.arrived) / ENTRY, true),
                _ => {
                    self.offsets[i].set([0., 0.]);
                    continue;
                }
            };
            moving = true;
            let [x, y] = self.edge(*v);
            let t = t.clamp(0., 1.) as f32;
            let distance = if entering {
                t * t
            } else {
                t * (0.42 + 0.58 * t)
            };
            let arc = (std::f32::consts::PI * t).sin();
            let bend = if v.species < 4 {
                arc * 29.
            } else {
                arc * (t * 27.).sin() * 1.8
            };
            self.offsets[i].set(if x == 0. {
                [bend, y * distance]
            } else {
                [x * distance, -bend]
            });
        }
        moving
    }

    fn advance(&mut self, now: f64) -> (bool, f64) {
        let mut changed = false;
        if now >= self.next {
            self.visit(now);
            changed = true;
        }
        for i in 0..2 {
            let Some(mut v) = self.visitors[i] else {
                continue;
            };
            if now >= v.until {
                changed = true;
                match v.phase {
                    Phase::Rest => {
                        // Preserve the crawler's progress when the turn replaces its idle loop.
                        if self.flying {
                            let elapsed = (now - v.arrived) as f32;
                            let (period, travel, pause, distance) = match v.species {
                                4 => (8., 4.8, 6., 36.),
                                6 => (6., 3.5, 5., 9.),
                                7 => (4., 2., 3., 20.),
                                _ => (1., 1., 1., 0.),
                            };
                            let t = elapsed % period;
                            v.crawl_offset = distance
                                * (t / travel)
                                    .min(1.)
                                    .min(((period - t) / (period - pause).max(0.01)).min(1.));
                        }
                        v.phase = Phase::Turn;
                        v.until = now + TURN;
                        v.hop = None;
                    }
                    Phase::Turn => {
                        v.phase = Phase::Escape;
                        v.until = now + EXIT;
                        let [dx, _] = self.edge(v);
                        if dx != 0. {
                            v.mirrored = (dx > 0.) != matches!(v.species, 1 | 2 | 4 | 6 | 7);
                        }
                    }
                    Phase::Escape => {
                        self.visitors[i] = None;
                        continue;
                    }
                }
            } else if v.hop.is_some_and(|t| now >= t) {
                self.relocate(&mut v);
                v.hop = None;
                changed = true;
            }
            self.visitors[i] = Some(v);
        }
        if self.visitors.iter().all(Option::is_none) && self.next.is_infinite() {
            self.next = now + 14. + (self.random() % 15) as f64;
        }
        let deadline = self.visitors.iter().flatten().fold(self.next, |t, v| {
            t.min(v.until).min(v.hop.unwrap_or(f64::INFINITY))
        });
        (changed, deadline)
    }

    pub fn overlay(&self, mut browser: El, c: Colony) -> El {
        if !c.visible {
            return browser;
        }
        let moving = c.moving;
        browser = browser.child(
            el().key(format!("flight-{moving}"))
                .absolute(0., 0.)
                .size(1., 1.)
                .inert()
                .on_layout(move |s: &mut State, _| s.flock.flying = moving),
        );
        for (i, visitor) in self.visitors.into_iter().enumerate() {
            let Some(v) = visitor else { continue };
            let Some([mut x, mut y]) = self.point(v.spot) else {
                continue;
            };
            let c = Colony {
                moving: moving && v.phase == Phase::Rest,
                ..c
            };
            let bug = match v.species {
                0 => c.lady(),
                1 => c.lantern(),
                2 => c.shell(false),
                3 => c.shell(true),
                4 => {
                    x += 28.;
                    y -= 1.;
                    c.grub(false)
                }
                5 => {
                    y -= 20.;
                    c.spider()
                }
                6 => {
                    x += 28.;
                    y -= 5.;
                    c.snail()
                }
                _ => {
                    x += 28.;
                    y += 3.;
                    c.beetle()
                }
            };
            let (w, h) = match v.species {
                4 => (44., 24.),
                5 => (24., 44.),
                6 => (44., 28.),
                7 => (44., 20.),
                _ => (24., 22.),
            };
            let mut flight = el()
                .key(format!("landing-{:?}-{:?}", v.spot, v.phase))
                .mount_whole()
                .transition(rune::Transition::none())
                .size(w, h)
                .inert();
            if moving && v.species < 4 && v.phase != Phase::Turn {
                // Wings unfold briefly on takeoff and tuck behind the shell on landing.
                for side in [-1., 1.] {
                    let wing = el()
                        .size(11., 6.)
                        .radius(3.)
                        .fill(rune::Color::srgb(0x93b6bf).alpha(0.74))
                        .absolute(6.5 + side * 9., 6.)
                        .rotate(side * 0.48);
                    flight = flight.child(wing.sequence(Sequence::new(
                        const {
                            &[
                                B::new(0.).opacity(0.),
                                B::new(0.07).translate(0., -4.),
                                B::new(0.14).scale(0.45),
                                B::new(0.21).translate(0., -5.),
                                B::new(0.28).scale(0.45),
                                B::new(0.35).translate(0., -4.),
                                B::new(0.42).scale(0.45),
                                B::new(0.49).translate(0., -4.),
                                B::new(0.56).scale(0.6),
                                B::new(0.65).opacity(0.),
                            ]
                        },
                    )));
                }
            }
            flight = flight.child(
                el().size(w, h)
                    .scale_xy(if v.mirrored { -1. } else { 1. }, 1.)
                    .child(bug),
            );
            if moving && v.phase == Phase::Rest && v.species < 4 {
                flight = flight.sequence(Sequence::new(LANDING));
            }
            if moving {
                flight = flight.live_offset(&self.offsets[i]);
            }
            // The hover observer stays over the perch; its children never capture presses.
            let mut flyer = el()
                .key(format!("flyer-{i}"))
                .transition(rune::Transition::none())
                .mount_whole()
                .absolute(x, y)
                .size(
                    if v.species == 4 {
                        80.
                    } else if v.species == 7 {
                        64.
                    } else {
                        w
                    },
                    h,
                )
                .motion(if moving {
                    rune::Spring::new(0.76, 0.)
                } else {
                    rune::Spring::NONE
                })
                .child(flight.absolute(v.crawl_offset, 0.));
            if v.phase == Phase::Rest {
                flyer = flyer.on_hover_change(move |s: &mut State, inside, tx| {
                    if inside
                        && !s.hide_bugs
                        && let Some(current) = &mut s.flock.visitors[i]
                        && tx.clock() - current.arrived >= ENTRY
                    {
                        current.until = 0.;
                        current.hop = None;
                        tx.wake_after(std::time::Duration::ZERO);
                    }
                    tx.live_only();
                });
            }
            browser = browser.child(flyer);
        }
        browser
    }
}

const LANDING: &[B] = &[
    B::new(0.),
    B::new(0.22).rotate(-0.18),
    B::new(0.39).translate(1., -4.).rotate(0.09),
    B::new(0.5),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crawler_comes_from_and_returns_beyond_window_edge() {
        for w in [680., 1080., 2048.] {
            let mut f = Flock {
                bounds: [0., 0., w, 736.],
                page: [328., 68., w - 328., 650.],
                search: [300., 12., w - 350., 40.],
                filters: [[16., 12., 90., 40.], [120., 12., 100., 40.]],
                flying: true,
                seed: 101,
                ..Default::default()
            };
            f.advance(0.);
            let x = f.point(Search).unwrap()[0] + 28.;
            assert!(f.move_visitors(0.));
            assert!(x + f.offsets[0].get()[0] > w);
            f.move_visitors(ENTRY);
            assert_eq!(f.offsets[0].get(), [0., 0.]);
            f.visitors[0].as_mut().unwrap().until = 1.;
            f.advance(1.);
            let turn = f.visitors[0].unwrap().until;
            f.advance(turn);
            let end = f.visitors[0].unwrap().until;
            f.move_visitors(end - 0.01);
            assert!(x + f.offsets[0].get()[0] > w);
            f.advance(end);
            assert!(f.visitors[0].is_none());
        }
    }

    #[test]
    fn visits_are_bounded_and_separated_by_quiet_time() {
        let mut f = Flock {
            bounds: [0., 0., 1080., 736.],
            page: [328., 16., 736., 720.],
            search: [16., 68., 296., 28.],
            filters: [[16., 104., 296., 28.], [16., 140., 296., 28.]],
            seed: 101,
            ..Flock::default()
        };
        let mut now = 0.;
        let mut seen = [false; 8];
        let mut counts = [false; 3];
        for _ in 0..2000 {
            let (_, deadline) = f.advance(now);
            let n = f.visitors.iter().flatten().count();
            counts[n] = true;
            if n == 0 {
                assert!(deadline - now >= 14.);
            }
            if let [Some(a), Some(b)] = f.visitors {
                assert_ne!(a.spot, b.spot);
            }
            for v in f.visitors.iter().flatten() {
                seen[v.species] = true;
            }
            assert!(deadline > now);
            now = deadline;
        }
        assert!(seen.into_iter().all(|value| value));
        assert_eq!(counts, [true; 3]);
    }
}

pub fn poll(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    let f = &mut s.flock;
    if s.hide_bugs || s.screen != crate::Screen::Detail {
        return false;
    }
    // Wait for the first detail layout, so the entrance starts outside a
    // measured window rather than at the origin of the old search header.
    if f.page[2] == 0. {
        tx.wake_after(std::time::Duration::from_millis(32));
        return false;
    }
    let previous = f.visitors[1].map(|v| v.spot);
    let (changed, deadline) = f.advance(now);
    if f.flying
        && let (Some(old), Some(v)) = (previous, f.visitors[1])
        && old != v.spot
    {
        tx.motion(rune::Spring::new(0.48, 0.));
    }
    let in_flight = f.flying && f.move_visitors(now);
    let delay = if in_flight {
        (deadline - now).min(1. / 120.)
    } else {
        deadline - now
    };
    tx.wake_after(std::time::Duration::from_secs_f64(delay.max(0.001)));
    changed
}

macro_rules! sprite {
    ($name:literal,$w:expr,$h:expr) => {{
        thread_local! {
            static ART: Pixels = {
                let bytes = include_bytes!(concat!("../art/paint/",$name,".rgba"));
                const WIDTH: usize = 256;
                let height = bytes.len() / (WIDTH * 4);
                Pixels::from_rgba(WIDTH as u32, height as u32, bytes.to_vec())
            };
        }
        ART.with(|pixels| el().size($w, $h).pixels(pixels))
    }};
}

pub fn runner(index: usize) -> El {
    // Normalize each original pose to face right, keeping the ladybug upright.
    match index % 3 {
        0 => sprite!("opal", 20., 17.).rotate(0.6),
        1 => sprite!("lady", 20., 17.).scale_xy(-1., 1.),
        _ => sprite!("kite", 20., 17.).rotate(2.4),
    }
}

#[derive(Clone, Copy)]
pub struct Colony {
    pub visible: bool,
    pub moving: bool,
}

impl Colony {
    pub fn new(cx: &Cx<State>, visible: bool) -> Self {
        Self {
            visible,
            moving: !cx.is_reduced_motion() && !cx.system_reduced_motion(),
        }
    }
    fn cycle(self, part: El, frames: &'static [B]) -> El {
        if self.moving {
            part.sequence(Sequence::new(frames).repeating().fps(24.))
        } else {
            part
        }
    }
    pub fn grub(self, typing: bool) -> El {
        let mut grub = el().size(44., 24.);
        grub = grub
            .child(self.cycle(
                sprite!("tail", 44., 24.).absolute(0., 0.),
                const {
                    &[
                        B::new(0.),
                        B::new(0.42).translate(4., -0.5),
                        B::new(0.84).translate(2., 0.),
                        B::new(1.6),
                    ]
                },
            ))
            .child(self.cycle(
                sprite!("mantle", 44., 24.).absolute(0., 0.),
                const {
                    &[
                        B::new(0.),
                        B::new(0.52).translate(1., -2.),
                        B::new(1.05).translate(1., 1.),
                        B::new(1.6),
                    ]
                },
            ));
        let head = sprite!("grub", 44., 24.).absolute(0., 0.);
        grub = grub.child(self.cycle(
            head,
            const {
                &[
                    B::new(0.),
                    B::new(0.55),
                    B::new(0.82).rotate(-0.08).translate(1., -1.),
                    B::new(1.1),
                    B::new(1.6),
                ]
            },
        ));
        if typing {
            grub.rotate(0.12)
        } else {
            self.cycle(
                grub,
                const {
                    &[
                        B::new(0.),
                        B::new(1.6).translate(12., 0.),
                        B::new(3.2).translate(24., 0.),
                        B::new(4.8).translate(36., 0.),
                        B::new(6.).translate(36., 0.),
                        B::new(6.6).translate(25., -1.),
                        B::new(8.),
                    ]
                },
            )
        }
    }
    pub fn shell(self, tag: bool) -> El {
        let wing = if tag {
            sprite!("kite", 24., 21.)
        } else {
            sprite!("opal", 24., 21.)
        };
        self.cycle(
            wing,
            const {
                &[
                    B::new(0.),
                    B::new(1.8),
                    B::new(2.).rotate(-0.18),
                    B::new(2.25).translate(-3., -1.).rotate(0.08),
                    B::new(2.55).translate(-3., 0.),
                    B::new(3.8).translate(-3., 0.),
                    B::new(4.2),
                ]
            },
        )
    }
    pub fn lady(self) -> El {
        let lady = sprite!("lady", 24., 20.);
        if self.moving {
            lady.sequence(Sequence::new(
                const {
                    &[
                        B::new(0.).translate(2., -6.).rotate(0.45),
                        B::new(0.32).translate(0., 1.).rotate(-0.12),
                        B::new(0.54),
                    ]
                },
            ))
        } else {
            lady
        }
    }
    pub fn lantern(self) -> El {
        let glow = el()
            .size(14., 14.)
            .radius(7.)
            .fill(rune::Color::srgb(0xffbc22).alpha(0.32))
            .shadow(0., 9., rune::Color::srgb(0xffb900))
            .absolute(0., 8.);
        let fly = el()
            .size(24., 22.)
            .child(self.cycle(
                glow,
                const { &[B::new(0.), B::new(1.).scale(0.55).opacity(0.18), B::new(2.)] },
            ))
            .child(sprite!("lantern", 24., 22.).absolute(0., 0.));
        self.cycle(
            fly,
            const {
                &[
                    B::new(0.),
                    B::new(1.).translate(-3., -4.).rotate(-0.12),
                    B::new(2.4).translate(-5., 1.),
                    B::new(3.6),
                ]
            },
        )
    }
    pub fn spider(self) -> El {
        let strand = el()
            .size(24., 44.)
            .child(
                el().size(1., 32.)
                    .fill(rune::Color::srgb(0x93879d))
                    .absolute(12., 0.),
            )
            .child(sprite!("spider", 24., 20.).absolute(0., 24.));
        self.cycle(
            strand,
            const {
                &[
                    B::new(0.),
                    B::new(1.5).translate(0., -6.),
                    B::new(2.).translate(0., -2.),
                    B::new(3.5),
                ]
            },
        )
    }
    pub fn snail(self) -> El {
        self.cycle(
            sprite!("snail", 44., 28.),
            const {
                &[
                    B::new(0.),
                    B::new(1.6).translate(5., 0.).rotate(-0.05),
                    B::new(3.5).translate(9., 0.),
                    B::new(5.).translate(9., 0.),
                    B::new(6.),
                ]
            },
        )
    }
    pub fn beetle(self) -> El {
        let berry = self.cycle(
            sprite!("berry", 16., 16.).absolute(28., 4.),
            const {
                &[
                    B::new(0.),
                    B::new(2.).rotate(2.5),
                    B::new(3.).rotate(2.5),
                    B::new(4.),
                ]
            },
        );
        let beetle = self.cycle(
            sprite!("beetle", 30., 20.).absolute(0., 0.),
            const {
                &[
                    B::new(0.),
                    B::new(0.25).rotate(-0.09).translate(1., -1.),
                    B::new(0.5),
                ]
            },
        );
        self.cycle(
            el().size(44., 20.).child(berry).child(beetle),
            const {
                &[
                    B::new(0.),
                    B::new(2.).translate(20., 0.),
                    B::new(3.).translate(20., 0.),
                    B::new(4.),
                ]
            },
        )
    }
}

pub fn gallery(_: &State, cx: &mut Cx<State>) -> El {
    let t = Theme::of(cx);
    let c = Colony::new(cx, true);
    let mut page = col()
        .w_full()
        .h_full()
        .fill(t.floor)
        .padding(XXL)
        .gap(M)
        .scroll(rune::ScrollSpec::default())
        .child(text("Terrarium").font(t.title).color(t.ink));
    for (name, home, bug) in [
        ("Pip", "Search field", c.grub(false)),
        ("Dot", "Ladybug", c.lady()),
        ("Wick", "Firefly", c.lantern()),
        ("Spindle", "Spider", c.spider()),
        ("Opal", "Jewel beetle", c.shell(false)),
        ("Kite", "Shield bug", c.shell(true)),
        ("Mallow", "Snail", c.snail()),
        ("Atlas", "Rhinoceros beetle", c.beetle()),
    ] {
        page = page.child(
            row()
                .w_full()
                .center_y()
                .gap(L)
                .fill(t.page)
                .radius(PANEL)
                .padding(L)
                .child(col().w(180.).h(96.).center().child(bug.scale(2.).inert()))
                .child(
                    col()
                        .gap(XS)
                        .child(text(name).font(t.heading).color(t.ink))
                        .child(text(home).font(t.body).color(t.muted).wrap()),
                ),
        );
    }
    page
}
