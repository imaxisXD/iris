//! The sheet a report is written on, over Settings: a spread like the slip that changes a key
//! (`key_slip`). On the pink page people type what happened; on the white one lies the whole report,
//! which is `report::Report::text` and nothing else, so what they read is what's copied and what
//! GitHub gets. Nothing leaves this computer before Copy or Open on GitHub is pressed.
//!
//! Settings keeps one for as long as it's open, up or not, with what was typed on it: a click beside
//! it loses nothing. Closing Settings throws that away.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::*;

use crate::controls::{self, Button};
use crate::interact::{self, Act, Anim, Curve, Live, act, mix};
use crate::page::wrap_text;
use crate::panel::{is_rtl_char, lead, reads_rtl};
use crate::parts::*;
use crate::pen;
use crate::report::{self, Report};
use crate::riso::{self, Plate, col, hue, ink};
use crate::settings::TITLE_BAR;
use crate::text_field::{self, Field, TextField};

const COMES: f32 = 0.18;
const GOES: f32 = 0.12;
const WIDEST: f32 = 800.0;
const TALLEST: f32 = 540.0;
const FOOT_H: f32 = 56.0;
/// The line about a newer Iris, over both pages.
const NEWS_H: f32 = 40.0;
const MARGIN: f32 = 18.0;
/// The example's box: four lines, or two where the window is too low for both boxes.
const EXAMPLE_H: f32 = 74.0;
const EXAMPLE_LOW: f32 = 44.0;
/// The line about the app, under the report.
const APP_H: f32 = 34.0;
/// Between the report and the line under it, so no words sit on the line.
const CLEAR: f32 = 4.0;

/// Between two buttons: the ring round one stays clear of the other.
const BETWEEN: f32 = 14.0;

/// The buttons, as `controls` knows them.
const APP: &str = "report-app";
const COPY: &str = "report-copy";
const GITHUB: &str = "report-github";
const NEWS: &str = "report-news";

const TITLE: &str = "Tell us what went wrong";
const WHAT: &str = "What happened?";
const EXAMPLE: &str = "Example sentence (optional)";
const EXAMPLE_NOTE: &str = "Make one up if yours is private: GitHub is public.";
const PROMISE: &str = "This is the whole report. Your text isn't in it unless you typed it here.";
const FULL: &str = "No more fits.";

/// How the last press went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Said {
    #[default]
    Nothing,
    Copied,
    NotCopied,
    /// The browser is on its way, which takes a slow PC several seconds.
    Opening,
    Opened,
    NotOpened,
}

impl Said {
    fn words(self) -> &'static str {
        match self {
            Said::Nothing => "GitHub is public and needs a free account.",
            Said::Copied => "Copied. Paste it where you need it.",
            Said::NotCopied => "Couldn't copy it. Try again.",
            Said::Opening => "Opening your browser…",
            Said::Opened => "Not sent yet. Press Create on GitHub to send it.",
            Said::NotOpened => "No browser opened. Copy the report instead.",
        }
    }
}

/// Where everything is, on a window `vw`×`vh`.
struct Plan {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pink: f32,
    news: f32,
    page_h: f32,
}

impl Plan {
    fn of(vw: f32, vh: f32, news: bool) -> Plan {
        let (w, h) = ((vw - 32.0).min(WIDEST), (vh - TITLE_BAR - 16.0).min(TALLEST));
        let news = if news { NEWS_H } else { 0.0 };
        Plan {
            x: ((vw - w) / 2.0).round(),
            y: (TITLE_BAR + (vh - TITLE_BAR - h) / 2.0).round(),
            w,
            h,
            pink: (w * 0.41).round(),
            news,
            page_h: h - FOOT_H - news,
        }
    }

    fn typing_w(&self) -> f32 {
        self.pink - 2.0 * MARGIN
    }

    /// How tall the box is that takes what happened: all that the rest leaves.
    fn what_h(&self) -> f32 {
        self.both_h() - self.example_h()
    }

    /// The example gets its four lines once what happened still has twice as much.
    fn example_h(&self) -> f32 {
        if self.both_h() >= EXAMPLE_H * 3.0 { EXAMPLE_H } else { EXAMPLE_LOW }
    }

    fn both_h(&self) -> f32 {
        self.page_h - WHAT_Y - 10.0 - body().line - note_h(self.typing_w()) - 6.0 - 16.0
    }

    fn report_w(&self) -> f32 {
        self.w - self.pink - 2.0 * MARGIN
    }

    fn report_y(&self) -> f32 {
        16.0 + wrapped_h(PROMISE, self.report_w()) + 10.0
    }

    /// It ends a little above the line under it: the one over the app's name, or else the foot's.
    fn report_h(&self, apps: bool) -> f32 {
        self.page_h - self.report_y() - CLEAR - if apps { 12.0 + APP_H } else { 2.0 }
    }
}

const WHAT_Y: f32 = 74.0;

fn wrapped_h(s: &str, w: f32) -> f32 {
    push_out(s, w, 11.0).len() as f32 * caption().line
}

fn note_h(w: f32) -> f32 {
    wrapped_h(EXAMPLE_NOTE, w)
}

/// What the sheet shows, for the window and for a picture of it.
pub struct Shown {
    pub report: Report,
    /// The newer Iris there is, when there's one.
    pub newer: Option<String>,
    pub said: Said,
    pub full: [bool; 2],
}

/// What can be pressed. In a picture nothing can.
#[derive(Clone)]
struct Presses {
    close: Act,
    copy: Act,
    github: Act,
    app: Act,
    updates: Act,
    /// A click on the report: the arrows then move it, not the caret.
    read: Act,
}

impl Presses {
    #[cfg(feature = "tooling")]
    fn none() -> Presses {
        let nothing = || act(|_, _| {});
        Presses { close: nothing(), copy: nothing(), github: nothing(), app: nothing(), updates: nothing(), read: nothing() }
    }
}

pub struct ReportSheet {
    up: bool,
    shown: Shown,
    fields: [Entity<TextField>; 2],
    focus: FocusHandle,
    /// The button Tab is on, while no box has the keyboard.
    on: Option<&'static str>,
    /// Who has the keyboard when it's away.
    back: FocusHandle,
    scroll: ScrollHandle,
    /// How far the report and the two boxes are scrolled and can be, as last seen.
    seen: Rc<std::cell::Cell<[f32; 5]>>,
    anim: Rc<RefCell<Anim>>,
}

impl ReportSheet {
    pub fn new(back: FocusHandle, cx: &mut Context<Self>) -> ReportSheet {
        let fields = [TextField::new_multiline("", cx), TextField::new_multiline("", cx)];
        fields[0].update(cx, |f, _| f.keep_to(|s| report::encoded(s).len() <= report::WHAT_FITS));
        fields[1].update(cx, |f, _| f.keep_to(|s| report::encoded(s).len() <= report::EXAMPLE_FITS));
        for f in &fields {
            cx.observe(f, |v: &mut ReportSheet, _, cx| {
                v.read_the_boxes(cx);
                cx.notify();
            })
            .detach();
        }
        ReportSheet {
            up: false,
            shown: Shown { report: Report::default(), newer: None, said: Said::Nothing, full: [false; 2] },
            fields,
            focus: cx.focus_handle(),
            on: None,
            back,
            scroll: ScrollHandle::new(),
            seen: Rc::default(),
            anim: Rc::default(),
        }
    }

    pub fn is_up(&self) -> bool {
        self.up
    }

    /// What was typed is what the report says. A report that has changed isn't the one that was sent.
    fn read_the_boxes(&mut self, cx: &App) {
        let [what, example] = self.fields.each_ref().map(|f| f.read(cx).content.clone());
        self.shown.full = self.fields.each_ref().map(|f| f.read(cx).full);
        let r = &mut self.shown.report;
        if (&r.what, &r.example) != (&what, &example) {
            (r.what, r.example) = (what, example);
            self.shown.said = Said::Nothing;
        }
    }

    /// Brings it up with what Iris did until now.
    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.up {
            // What was typed is still there, so what was left out still is too.
            let without_app = self.shown.report.without_app;
            self.shown.report = Report::new(crate::computer::facts(cx), &crate::record::entries(), crate::record::now());
            self.shown.report.without_app = without_app;
            self.shown.said = Said::Nothing;
            self.shown.newer = crate::update_watch::verdict(cx).target().map(|v| v.to_string());
            self.read_the_boxes(cx);
            self.scroll = ScrollHandle::new();
            self.on = None;
            self.up = true;
        }
        let first = self.fields[0].read(cx).focus_handle().clone();
        window.focus(&first, cx);
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.up = false;
        let back = self.back.clone();
        window.focus(&back, cx);
        cx.notify();
    }

    fn say(&mut self, said: Said, cx: &mut Context<Self>) {
        self.shown.said = said;
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let me = cx.entity().downgrade();
        crate::live::put_on_clipboard_then(self.shown.report.text(), cx, move |landed, cx| {
            let _ = me.update(cx, |v, cx| v.say(if landed.is_ok() { Said::Copied } else { Said::NotCopied }, cx));
        });
    }

    fn github(&mut self, cx: &mut Context<Self>) {
        // Pressed again while it opens: one page is enough.
        if self.shown.said == Said::Opening {
            return;
        }
        self.say(Said::Opening, cx);
        // One that never says how it went doesn't keep the button from being pressed again.
        cx.spawn(async move |me, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(15)).await;
            let _ = me.update(cx, |v, cx| if v.shown.said == Said::Opening { v.say(Said::Nothing, cx) });
        })
        .detach();
        let me = cx.entity().downgrade();
        controls::open_url_then(&self.shown.report.url(), cx, move |opened, cx| {
            let _ = me.update(cx, |v, cx| {
                // Typed on meanwhile, it's another report, and that one hasn't gone anywhere.
                if v.shown.said == Said::Opening {
                    v.say(if opened { Said::Opened } else { Said::NotOpened }, cx);
                }
            });
        });
    }

    fn presses(&self, cx: &Context<Self>) -> Presses {
        let me = cx.entity().downgrade();
        let on = |f: fn(&mut ReportSheet, &mut Window, &mut Context<ReportSheet>)| {
            let me = me.clone();
            act(move |window, cx| {
                let _ = me.update(cx, |v, cx| if v.up { f(v, window, cx) });
            })
        };
        Presses {
            close: on(|v, window, cx| v.close(window, cx)),
            copy: on(|v, _, cx| v.copy(cx)),
            github: on(|v, _, cx| v.github(cx)),
            app: on(|v, _, cx| {
                v.shown.report.without_app ^= true;
                v.say(Said::Nothing, cx);
            }),
            updates: on(|v, window, cx| {
                v.close(window, cx);
                cx.defer(|cx| crate::open_settings(crate::settings::Page::Updates, cx));
            }),
            read: on(|v, window, cx| {
                v.on = None;
                let report = v.focus.clone();
                window.focus(&report, cx);
            }),
        }
    }

    /// The buttons Tab goes to after the boxes, those there are. Esc closes, so Close isn't one.
    fn buttons(&self) -> Vec<&'static str> {
        let app = (!self.shown.report.apps().is_empty()).then_some(APP);
        let news = self.shown.newer.is_some().then_some(NEWS);
        app.into_iter().chain([COPY, GITHUB]).chain(news).collect()
    }

    /// The button the keyboard is on.
    fn keyed(&self, window: &Window) -> Option<&'static str> {
        self.on.filter(|b| self.focus.is_focused(window) && self.buttons().contains(b))
    }

    /// Tab goes round the boxes and the buttons, never to anything on the page underneath.
    fn next_stop(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let boxes = self.fields.each_ref().map(|f| f.read(cx).focus_handle().clone());
        let buttons = self.buttons();
        let n = boxes.len() + buttons.len();
        let now = boxes.iter().position(|b| b.is_focused(window))
            .or_else(|| self.keyed(window).and_then(|k| buttons.iter().position(|b| *b == k)).map(|i| boxes.len() + i));
        let to = match now {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None => if back { n - 1 } else { 0 },
        };
        self.on = to.checked_sub(boxes.len()).map(|i| buttons[i]);
        window.focus(boxes.get(to).unwrap_or(&self.focus), cx);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for ReportSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduce = crate::live_slip::reduce_motion();
        let (scale, size) = (window.scale_factor(), window.viewport_size());
        let (vw, vh) = (f32::from(size.width) / zoom(), f32::from(size.height) / zoom());
        let up = self.up;
        let fields = self.fields.each_ref().map(|f| Field::of(f, window, cx));
        let presses = self.presses(cx);
        let anim = self.anim.clone();
        anim.borrow_mut().keyed = self.keyed(window).map(str::to_string);
        let (shown, scroll) = (&self.shown, &self.scroll);
        let sheet = interact::build(&anim, reduce, window, cx, || {
            let l = interact::get().unwrap_or_else(|| Live::still_at(scale));
            let veil = crate::veil::over(&l, "report-veil", up, vw, vh, scale, presses.close.clone());
            let k = l.track("report-sheet", if up { 1.0 } else { 0.0 }, Curve::Ease(if up { COMES } else { GOES }));
            // Coming, it's there from its first frame: what's typed at once lands in its box.
            if k <= 0.001 && !up {
                return None;
            }
            let plan = Plan::of(vw, vh, shown.newer.is_some());
            let rise = if up && !reduce { 12.0 * (1.0 - k) } else { 0.0 };
            let mut paper = draw(shown, &plan, Some(&fields), Some(scroll), &presses, scale).id("report-sheet");
            if up {
                paper = paper.occlude();
            }
            Some(div().absolute().top_0().left_0().size_full()
                .children(veil.map(|v| at(v, 0.0, 0.0)))
                .child(at(paper, plan.x, plan.y + rise).opacity(k)))
        });
        let Some(sheet) = sheet else { return div().absolute().size_0() };
        if !up {
            // Going, it's only a picture.
            return sheet;
        }
        // Once laid out, the report and the boxes know whether they're longer than their places.
        let (handle, seen, boxes) = (self.scroll.clone(), self.seen.clone(), self.fields.clone());
        let look_again = canvas(|_, _, _| (), move |_, _, window, cx| {
            let [a, b] = boxes.each_ref().map(|f| f.read(cx).scrolled());
            let now = [f32::from(handle.max_offset().y).max(0.0), a.0, a.1, b.0, b.1];
            if seen.replace(now).iter().zip(now).any(|(was, is)| (is - was).abs() > 0.5) {
                window.refresh();
                window.request_animation_frame();
            }
        });
        sheet
            .track_focus(&self.focus)
            .capture_action(cx.listener(|v, _: &text_field::NextField, window, cx| v.next_stop(false, window, cx)))
            .capture_action(cx.listener(|v, _: &text_field::PreviousField, window, cx| v.next_stop(true, window, cx)))
            .capture_action(cx.listener(|v, _: &text_field::Cancel, window, cx| {
                v.close(window, cx);
                cx.stop_propagation();
            }))
            .on_key_down(cx.listener(|v, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => v.close(window, cx),
                    "tab" => v.next_stop(e.keystroke.modifiers.shift, window, cx),
                    "enter" | "return" | "space" if v.keyed(window).is_some() => {
                        // Held down, it would press over and over.
                        if let Some(on) = v.keyed(window).filter(|_| !e.is_held) {
                            let p = v.presses(cx);
                            let press = match on { APP => p.app, COPY => p.copy, GITHUB => p.github, _ => p.updates };
                            // Once this is over: the press takes the sheet itself.
                            window.defer(cx, move |window, cx| press(window, cx));
                        }
                    }
                    // These two move the report from anywhere: the boxes have no use for them.
                    key if matches!(key, "pageup" | "pagedown") || !v.fields.iter().any(|f| f.read(cx).focus_handle().is_focused(window)) => {
                        if !scroll_key(key, &v.scroll, 200.0) {
                            return;
                        }
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(look_again.absolute().size_0())
    }
}

/// A picture of it over a window `vw`×`vh`.
#[cfg(feature = "tooling")]
pub fn picture(shown: &Shown, vw: f32, vh: f32, scale: f32) -> Div {
    let plan = Plan::of(vw, vh, shown.newer.is_some());
    let veil = crate::veil::over(&Live::still_at(scale), "report-veil", true, vw, vh, scale, act(|_, _| {}));
    div().absolute().top_0().left_0().size_full()
        .children(veil.map(|v| at(v, 0.0, 0.0)))
        .child(at(draw(shown, &plan, None, None, &Presses::none(), scale), plan.x, plan.y))
}

fn draw(s: &Shown, p: &Plan, fields: Option<&[Field; 2]>, scroll: Option<&ScrollHandle>, on: &Presses, scale: f32) -> Div {
    let pink = Plate { w: p.pink - 1.0, h: p.page_h, scale };
    let pink_page = riso::cached(format!("report-pink-{}-{}", pink.w, pink.h), &pink, || {
        let mut all = pink.mask();
        all.data_mut().fill(255);
        riso::print_with(&pink, (244, 160, 194), 146, 1.0, 1.0, &all, 1.0, |c| c)
    });
    let line = |w: f32| sized(w, 3.0).overflow_hidden().child(at(pen_rule(91, w + 12.0, col(hue::I12), 1.2), -4.0, 0.0));
    let between = sized(4.0, p.page_h).overflow_hidden().child(drawn(4.0, p.page_h, pen::hand_line_vertical(52, 0.5, 2.0, -3.0, p.page_h + 12.0), Some(1.2), col(hue::I12)));
    let mut paper = crate::toast::paper_shadow(sized(p.w, p.h), p.w, p.h, 8.0, 6.0, 0.18)
        .child(at(sized(p.w, p.h).bg(col(ink::PAPER)), 0.0, 0.0))
        .child(at(printed(p.w, p.h, &riso::grain(p.w, p.h, scale, 0.12)), 0.0, 0.0))
        .child(at(printed(pink.w, pink.h, &pink_page), 1.0, p.news))
        .child(at(between, p.pink - 2.0, p.news))
        .child(at(line(p.w - 1.0), 0.5, p.news + p.page_h - 1.5));
    if let Some(newer) = &s.newer {
        paper = paper.child(at(news(newer, p, on, scale), 0.0, 0.0)).child(at(line(p.w - 1.0), 0.5, p.news - 1.5));
    }
    paper
        .child(at(hand_outline(733, 0.5, 2.0, p.w, p.h, col(hue::I12), 1.6), 0.0, 0.0))
        .child(at(typing(s, p, fields, scale), 0.0, p.news))
        .child(at(whole_report(s, p, scroll, on, scale), p.pink, p.news))
        .child(at(foot(s, p, on, scale), 0.0, p.news + p.page_h))
}

fn news(newer: &str, p: &Plan, on: &Presses, scale: f32) -> Div {
    let words = format!("Iris {newer} is out. It may already fix this.");
    row().w(z(p.w)).h(z(NEWS_H)).px(z(MARGIN)).items_center()
        .child(t(words, body(), hue::I12))
        .child(grow())
        .child(controls::button(&Button::secondary("See the update").compact().id(NEWS), scale, on.updates.clone()).0)
}

/// The pink page: what happened, and a sentence to try it with.
fn typing(s: &Shown, p: &Plan, fields: Option<&[Field; 2]>, scale: f32) -> Div {
    let (w, what_h) = (p.typing_w(), p.what_h());
    let title = with_zoom_for_brush(TITLE, 26.0, w);
    let boxed = |i: usize, label: &str, typed: &str, h: f32| {
        let field = fields.map(|f| &f[i]);
        let edge = if field.is_some_and(|f| f.focused) { 2.0 } else { 1.1 };
        let ts = body();
        let inside = match field {
            Some(f) => text_field::area(f, label, w - 20.0, h - 14.0, ts, ts.line),
            None => styled(ts, hue::I12).w(z(w - 20.0)).h(z(h - 14.0)).overflow_hidden()
                .children(typed.split('\n').map(|l| wrapped(div().min_h(z(ts.line)), l, ts, w - 20.0))).into_any_element(),
        };
        sized(w, h)
            .child(at(hand_fill(81 + i as i64, 0.4, w, h, col(ink::PAPER)), 0.0, 0.0))
            .child(at(hand_outline(83 + i as i64, 0.45, 2.0, w, h, col(hue::I12), edge), 0.0, 0.0))
            .child(at(inside, 10.0, 7.0))
            .children(field.and_then(|f| more_mark(f.scrolled, h - 10.0, scale)).map(|m| at(m, w - 8.5, 5.0)))
    };
    let label = |words: &'static str, full: bool| {
        let r = row().w(z(w)).gap(z(8.0)).items_baseline().child(t(words, body(), hue::I12)).child(grow());
        if full { r.child(t(FULL, caption(), hue::I12)) } else { r }
    };
    let example_y = WHAT_Y + what_h + 10.0;
    let example_label = if s.full[1] { "Example sentence" } else { EXAMPLE };
    sized(p.pink, p.page_h)
        .child(at(title, MARGIN, 14.0))
        .child(at(label(WHAT, s.full[0]), MARGIN, WHAT_Y - body().line - 4.0))
        .child(at(boxed(0, WHAT, &s.report.what, what_h), MARGIN, WHAT_Y))
        .child(at(label(example_label, s.full[1]), MARGIN, example_y))
        .child(at(para_out(EXAMPLE_NOTE, caption(), hue::I11, w), MARGIN, example_y + body().line))
        .child(at(boxed(1, EXAMPLE, &s.report.example, p.example_h()), MARGIN, example_y + body().line + note_h(w) + 6.0))
}

/// The report's own scroll mark, in a box that holds more than it shows. `room` is the box's height.
fn more_mark((down, travel): (f32, f32), room: f32, scale: f32) -> Option<Div> {
    if travel <= 0.5 {
        return None;
    }
    let len = (room * room / (room + travel)).clamp(14.0, room);
    Some(sized(6.0, room).child(at(scroll_thumb_cut(len, room, scale), 0.0, (down / travel).min(1.0) * (room - len))))
}

/// The headline, smaller when its page is too narrow for it.
fn with_zoom_for_brush(words: &str, size: f32, room: f32) -> Stateful<Div> {
    let size = size * (room / brush_w(words, size)).min(1.0);
    t(words.to_string(), brush(size), hue::I12).id("report-title").role(Role::Heading).aria_label(words.to_string())
}

/// The white page: every word that would go out, and the way to take the app's name out.
fn whole_report(s: &Shown, p: &Plan, scroll: Option<&ScrollHandle>, on: &Presses, scale: f32) -> Div {
    let w = p.report_w();
    let apps = s.report.apps();
    let (y, h) = (p.report_y(), p.report_h(!apps.is_empty()));
    let text = s.report.text();
    let words = column().w(z(w - 16.0)).py(z(6.0)).gap(z(6.0)).children(text.split('\n').enumerate().map(|(i, line)| {
        let entry = styled(caption(), hue::I11).flex_none().w(z(w - 16.0)).min_h(z(caption().line));
        wrapped(entry, line, caption(), w - 16.0)
            // Read a line at a time, as it's seen. Its words are its value: Windows reads nothing out for
            // a label that only has a name.
            .id(("report-line", i)).role(Role::Label).aria_value(line.to_string())
    }));
    let mut page = div().id("report-text").w(z(w)).h(z(h)).overflow_y_scroll().child(words)
        .role(Role::Document).aria_label("The whole report");
    let read = on.read.clone();
    page = page.on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| read(window, cx));
    let mut bar = None;
    if let Some(handle) = scroll {
        page = page.track_scroll(handle);
        let travel = (f32::from(handle.max_offset().y) / zoom()).max(0.0);
        bar = ink_scrollbar("report-scrollbar", "Scroll the report", handle, h - 8.0, travel, scale);
    }
    let rule = |seed: i64| pen_rule(seed, w, riso::over(hue::I12, 0.3, ink::PAPER), 1.0);
    let mut d = sized(p.w - p.pink, p.page_h)
        .child(at(para_out(PROMISE, caption(), hue::I12, w), MARGIN, 16.0))
        .child(at(rule(761), MARGIN, y - 2.0))
        .child(at(page, MARGIN, y))
        .children(bar.map(|b| at(b, MARGIN + w - 10.0, y + 4.0)));
    if !apps.is_empty() {
        d = d.child(at(rule(765), MARGIN, y + h + CLEAR))
            .child(at(app_line(&apps, s.report.without_app, w, on, scale), MARGIN, y + h + CLEAR + 5.0));
    }
    d
}

/// `line` in `d`, over as many rows as it needs in `w`.
fn wrapped(d: Div, line: &str, ts: Ts, w: f32) -> Div {
    match rtl_rows(line, ts, w) {
        Some(rows) => d.flex().flex_col().children(rows.into_iter().map(|r| div().whitespace_nowrap().child(r))),
        None => d.whitespace_normal().child(line.to_string()),
    }
}

/// A line of the report with Arabic or Hebrew in it, broken into rows here: left to wrap by itself,
/// its rows are drawn last first. None for any other line.
fn rtl_rows(line: &str, ts: Ts, w: f32) -> Option<Vec<String>> {
    if !line.chars().any(is_rtl_char) {
        return None;
    }
    // Rows after the first read the way the words do, not the way our English label does.
    let rtl = reads_rtl(line.split_once(": ").map_or(line, |(_, words)| words)).unwrap_or(false);
    let (rows, _) = wrap_text(line, ts, w, None);
    Some(rows.into_iter().enumerate().map(|(i, r)| if i == 0 { r } else { format!("{}{r}", lead(&r, rtl)) }).collect())
}

/// Which apps the report names: the one, if its name fits in `room`, or how many.
fn names_apps(apps: &[&str], room: f32) -> String {
    match apps {
        [one] => Some(format!("It names {one}.")).filter(|s| measured_w(caption(), s) <= room).unwrap_or("It names one app.".into()),
        _ => format!("It names {} apps.", apps.len()),
    }
}

fn app_line(apps: &[&str], out: bool, w: f32, on: &Presses, scale: f32) -> Div {
    let names = if apps.len() == 1 { "app's name" } else { "apps' names" };
    let (words, button) = if out { (format!("The {names} {} left out.", if apps.len() == 1 { "is" } else { "are" }), "Put back") } else { (String::new(), "Leave out") };
    let button = Button::secondary(button).compact().id(APP).label(format!("{button}: {names}"));
    let words = if out { words } else { names_apps(apps, w - 10.0 - button.width()) };
    row().w(z(w)).h(z(APP_H)).gap(z(10.0)).items_center()
        .child(div().flex_1().min_w_0().overflow_hidden().child(styled(caption(), hue::I11).w_full().truncate().child(words)))
        .child(controls::button(&button, scale, on.app.clone()).0)
}

fn foot(s: &Shown, p: &Plan, on: &Presses, scale: f32) -> Div {
    let l = interact::get().unwrap_or_else(|| Live::still_at(scale));
    let (w, h) = (key_hint_w("esc", "Close") + 12.0, 30.0);
    let hint = |hover: f32| row().h(z(h)).pl(z(6.0)).items_center().child(key_hint_in("esc", "Close", mix(hue::I10, hue::I12, hover), scale)).into_any_element();
    let pressed = on.close.clone();
    let close = interact::pressable(&l, "report-close", w, h, 0.97, Some(on.close.clone()), hint).cursor_pointer()
        .role(Role::Button).aria_label("Close")
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| pressed(window, cx));
    let said = s.said.words();
    let (copy, github) = (Button::secondary("Copy report").id(COPY), Button::primary("Open on GitHub").id(GITHUB));
    let room = p.w - MARGIN * 2.0 + 6.0 - w - copy.width() - github.width() - 14.0 - BETWEEN - 10.0;
    row().w(z(p.w)).h(z(FOOT_H)).pl(z(MARGIN - 6.0)).pr(z(MARGIN)).items_center()
        .child(close)
        .child(grow())
        .child(para_out(said, caption(), hue::I11, room.min(mono_w(said, 11.0, 0.0) + 1.0)).id("report-said").role(Role::Label).aria_value(said))
        .child(div().flex_none().w(z(14.0)))
        .child(controls::button(&copy, scale, on.copy.clone()).0)
        .child(div().flex_none().w(z(BETWEEN)))
        .child(controls::button(&github, scale, on.github.clone()).0)
}

/// What the scenes show.
#[cfg(feature = "tooling")]
pub fn sample(which: &str) -> Option<Shown> {
    let mut s = Shown { report: report::sample(), newer: None, said: Said::Nothing, full: [false; 2] };
    match which {
        "empty" => s.report.what.clear(),
        "written" => s.report.example = "hey can you sent me the file".into(),
        "hindi" => (s.report.what, s.report.example) = ("फिक्स दबाने पर कुछ नहीं होता।".into(), "मै घर जा रहा हु".into()),
        "full" => {
            let long = "Friendly stops half way and the box stays empty, every time I press it. ".repeat(20);
            s.report.what = report::fitting(&long, report::WHAT_FITS).into();
            s.report.example = report::fitting(&long, report::EXAMPLE_FITS).into();
            s.full = [true; 2];
        }
        // What real people have, all at once: `worst-<story>` is only another story on the left.
        "worst" | "worst-link" | "worst-arabic" | "worst-lines" | "worst-letter" => {
            s.report.worst();
            s.newer = Some("0.17.10".into());
            s.said = Said::Opened;
            let (what, example) = match which {
                "worst-link" => ("It breaks on https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved every time", "Q3_Board_Deck_FINAL_revised_v12_approved_by_legal_edited.pdf"),
                "worst-arabic" => ("عند الضغط على إصلاح لا يحدث شيء، ثم تظهر رسالة Iris فارغة.", "انا ذهبت الى المدرسه امس"),
                "worst-lines" => ("Three things:\n\n1. Fix stops 👩🏽‍💻\n2. Friendly is empty\n3. Benachrichtigungseinstellungen werden übersetzt", "hey Aleksandra Wiśniewska-Kowalczyk,\ncan you sent me the file\nthx"),
                "worst-letter" => ("x", "k"),
                _ => ("Friendly stops half way and the box stays empty, and then nothing I press does anything until I close the window and open Teams again.", "i have told Aleksandra Wiśniewska-Kowalczyk the file are ready and its look fine to me but she dont answer"),
            };
            (s.report.what, s.report.example) = (what.into(), example.into());
        }
        "copied" => s.said = Said::Copied,
        "opening" => s.said = Said::Opening,
        "opened" => s.said = Said::Opened,
        "failed" => s.said = Said::NotOpened,
        "no-app" => s.report.without_app = true,
        // No app went wrong, so none is named.
        "no-names" => s.report.name_no_apps(),
        "newer" => s.newer = Some("0.18.0".into()),
        _ => return None,
    }
    Some(s)
}

#[cfg(all(test, feature = "tooling"))]
mod tests {
    use super::*;
    use crate::controls::{OPENED, OPENING_FAILS};
    use crate::record::{self, AppName, Line, ReadWhy};
    use core::prelude::v1::{drop, test}; // the globs above have their own
    use gpui::{TestAppContext, VisualTestContext};

    /// The sheet over a page that counts the keys that reach it.
    struct Page {
        sheet: Entity<ReportSheet>,
        focus: FocusHandle,
        keys: usize,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full().track_focus(&self.focus).on_key_down(cx.listener(|v, _, _, _| v.keys += 1)).child(self.sheet.clone())
        }
    }

    fn page(cx: &mut TestAppContext) -> (Entity<Page>, &mut VisualTestContext) {
        cx.update(text_field::init);
        let (page, cx) = cx.add_window_view(|_, cx| {
            let focus = cx.focus_handle();
            let back = focus.clone();
            Page { sheet: cx.new(|cx| ReportSheet::new(back, cx)), focus, keys: 0 }
        });
        (page, cx)
    }

    fn up(page: &Entity<Page>, cx: &mut VisualTestContext) -> Entity<ReportSheet> {
        let sheet = page.read_with(cx, |p, _| p.sheet.clone());
        cx.update(|window, cx| sheet.update(cx, |s, cx| s.show(window, cx)));
        cx.run_until_parked();
        sheet
    }

    fn text(sheet: &Entity<ReportSheet>, cx: &mut VisualTestContext) -> String {
        sheet.read_with(cx, |s, _| s.shown.report.text())
    }

    fn decoded(s: &str) -> String {
        let b = s.as_bytes();
        let (mut out, mut i) = (vec![], 0);
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }

    #[gpui::test]
    fn what_is_typed_is_shown_and_exactly_that_goes_to_github_and_is_copied(cx: &mut TestAppContext) {
        record::take_for_test();
        record::say(Line::ReadFailed { why: ReadWhy::Nothing(record::Nothing::NoText), ms: 40, app: AppName::of(Some("Teams")) });
        let (page, cx) = page(cx);
        let sheet = up(&page, cx);
        let example = |s: &Entity<ReportSheet>, cx: &mut VisualTestContext| s.read_with(cx, |s, cx| s.fields[1].read(cx).content.clone());
        cx.simulate_input("It stops & says nothing");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("hey can you sent it");
        assert_eq!(example(&sheet, cx), "hey can you sent it", "Tab goes to the other box");
        let shown = text(&sheet, cx);
        assert!(shown.starts_with("What happened: It stops & says nothing\nExample: hey can you sent it\n"), "{shown}");
        assert!(shown.contains("App: Teams"));

        cx.update(|_, cx| sheet.update(cx, |s, cx| {
            s.github(cx);
            assert_eq!(s.shown.said, Said::Opening);
            s.github(cx);
        }));
        cx.run_until_parked();
        assert_eq!(OPENED.with(|o| o.borrow().len()), 1, "pressed twice, opened once");
        let opened = OPENED.with(|o| o.borrow_mut().pop()).expect("it opened");
        assert_eq!(decoded(opened.split_once("&body=").unwrap().1), shown);
        assert_eq!(sheet.read_with(cx, |s, _| s.shown.said), Said::Opened);

        // Typing makes it another report, which hasn't gone anywhere.
        cx.simulate_input("!");
        assert_eq!(sheet.read_with(cx, |s, _| s.shown.said), Said::Nothing);
        OPENING_FAILS.with(|f| f.set(true));
        cx.update(|_, cx| sheet.update(cx, |s, cx| s.github(cx)));
        cx.run_until_parked();
        assert_eq!(sheet.read_with(cx, |s, _| s.shown.said), Said::NotOpened);
        OPENING_FAILS.with(|f| f.set(false));
    }

    #[gpui::test]
    fn opening_it_sends_nothing_and_what_was_typed_outlasts_closing_it(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let sheet = up(&page, cx);
        cx.simulate_input("It froze");
        let letters = page.read_with(cx, |p, _| p.keys);
        cx.simulate_keystrokes("tab escape");
        assert!(!sheet.read_with(cx, |s, _| s.is_up()));
        assert_eq!(page.read_with(cx, |p, _| p.keys), letters, "neither did anything on the page under it");
        let focus = page.read_with(cx, |p, _| p.focus.clone());
        assert!(cx.update(|window, _| focus.is_focused(window)), "the page has the keyboard again");
        up(&page, cx);
        assert!(text(&sheet, cx).starts_with("What happened: It froze\n"));
        assert!(OPENED.with(|o| o.borrow().is_empty()));
    }

    #[gpui::test]
    fn a_long_story_stops_where_it_no_longer_fits(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let sheet = up(&page, cx);
        cx.simulate_input(&"य".repeat(400));
        let (what, full) = sheet.read_with(cx, |s, _| (s.shown.report.what.clone(), s.shown.full));
        assert!(report::encoded(&what).len() <= report::WHAT_FITS && what.chars().count() > 100, "{}", what.len());
        assert_eq!(full, [true, false]);
        assert!(sheet.read_with(cx, |s, _| s.shown.report.url().len()) <= report::LONGEST);
    }

    #[gpui::test]
    fn tab_reaches_every_button_and_return_presses_it(cx: &mut TestAppContext) {
        record::take_for_test();
        record::say(Line::ReadFailed { why: ReadWhy::Nothing(record::Nothing::NoText), ms: 40, app: AppName::of(Some("Teams")) });
        let (page, cx) = page(cx);
        let sheet = up(&page, cx);
        let on = |cx: &mut VisualTestContext| cx.update(|window, cx| {
            let s = sheet.read(cx);
            s.fields.iter().position(|f| f.read(cx).focus_handle().is_focused(window)).map(|i| ["what", "example"][i]).or(s.keyed(window))
        });
        let mut round = vec![];
        for _ in 0..5 {
            round.push(on(cx).unwrap());
            cx.simulate_keystrokes("tab");
        }
        assert_eq!(round, ["what", "example", APP, COPY, GITHUB]);
        assert_eq!(on(cx), Some("what"), "and round again");
        cx.simulate_keystrokes("tab shift-tab shift-tab");
        assert_eq!(on(cx), Some(GITHUB), "and back");
        assert!(OPENED.with(|o| o.borrow().is_empty()), "getting there presses nothing");
        cx.simulate_keystrokes("enter");
        assert_eq!(OPENED.with(|o| o.borrow_mut().drain(..).count()), 1);
        cx.simulate_keystrokes("shift-tab shift-tab space");
        assert!(sheet.read_with(cx, |s, _| s.shown.report.without_app), "Space leaves the app out");
        assert_eq!(on(cx), Some(APP), "and stays there, to put it back");
        assert_eq!(page.read_with(cx, |p, _| p.keys), 0, "nothing reached the page under it");
        cx.simulate_keystrokes("tab tab tab");
        cx.simulate_input("It froze");
        assert_eq!(on(cx), Some("what"));
        assert!(text(&sheet, cx).starts_with("What happened: It froze\n"));
    }

    #[gpui::test]
    fn the_wheel_moves_a_long_story_and_typing_brings_the_caret_back(cx: &mut TestAppContext) {
        let (page, cx) = page(cx);
        let sheet = up(&page, cx);
        let at = |cx: &mut VisualTestContext| sheet.read_with(cx, |s, cx| s.fields[1].read(cx).scrolled());
        cx.simulate_keystrokes("tab");
        cx.simulate_input("short");
        assert_eq!(at(cx), (0.0, 0.0), "it all shows");
        cx.simulate_input(&" and then some more of it".repeat(12));
        let (down, travel) = at(cx);
        assert!(travel > 30.0 && (down - travel).abs() < 0.5, "at its end, with the caret: {down} of {travel}");

        let field = sheet.read_with(cx, |s, _| s.fields[1].clone());
        let wheel = |dy: f32, cx: &mut VisualTestContext| {
            let moved = field.update(cx, |f, cx| f.wheel(px(dy), cx));
            cx.run_until_parked();
            moved
        };
        assert!(wheel(1000.0, cx));
        assert_eq!(at(cx).0, 0.0, "its start shows, and stays when it's drawn again");
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(at(cx).0, 0.0);
        assert!(!wheel(10.0, cx), "nothing above the start");
        cx.simulate_input("!");
        let (down, travel) = at(cx);
        assert!((down - travel).abs() < 0.5, "typing shows where it's typed: {down} of {travel}");
    }

    #[test]
    fn an_arabic_story_reads_from_its_first_row_down() {
        let story = "What happened: عند الضغط على إصلاح لا يحدث شيء، ثم تظهر رسالة Iris فارغة.";
        let rows = rtl_rows(story, caption(), 200.0).unwrap();
        assert!(rows.len() > 1 && rows[0].starts_with("What happened: عند"), "{rows:?}");
        let words = |s: &str| s.replace(['\u{200E}', '\u{200F}'], "").split_whitespace().map(String::from).collect::<Vec<_>>();
        assert_eq!(words(&rows.join(" ")), words(story));
        assert_eq!(rtl_rows("What happened: It froze", caption(), 40.0), None);
    }

    #[test]
    fn one_app_is_named_if_it_fits_and_more_are_counted() {
        assert_eq!(names_apps(&["Teams"], 240.0), "It names Teams.");
        assert_eq!(names_apps(&["A very long name for one app, forty long"], 240.0), "It names one app.");
        assert_eq!(names_apps(&["Teams", "Slack"], 240.0), "It names 2 apps.");
    }

    #[test]
    fn it_fits_every_window_settings_can_be() {
        for (vw, vh) in [(680.0, 420.0), (680.0, 900.0), (940.0, 768.0), (1600.0, 1000.0)] {
            for news in [false, true] {
                let p = Plan::of(vw, vh, news);
                assert!(p.x >= 16.0 && p.x + p.w <= vw - 16.0 && p.y >= TITLE_BAR && p.y + p.h <= vh, "{vw}×{vh}");
                assert!(p.what_h() >= body().line * 2.0 + 14.0, "two lines of what happened on {vw}×{vh}: {}", p.what_h());
                assert_eq!(p.example_h(), if vh > 420.0 { EXAMPLE_H } else { EXAMPLE_LOW }, "{vw}×{vh}");
                assert!(p.report_h(true) >= caption().line * 5.0, "five lines of the report on {vw}×{vh}: {}", p.report_h(true));
            }
        }
    }
}
