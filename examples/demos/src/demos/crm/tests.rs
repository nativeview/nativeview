//! The CRM on screens of different sizes.

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NV_POINTER_TYPE_TOUCH, NodeId, PointerEventInput, ScrollEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_backend_skia::text::CosmicTextEngine;
use nativeview_backend_skia::{PixelBuffer, SkiaBackend};
use nativeview_engine::{LayoutRect, StoreBackend, Viewport};
use nativeview_interop::traits::{ContainerSize, Locale, SafeAreaInsets, TraitOverrides};
use nativeview_layout::TaffyStoreLayout;
use nativeview_router::Routable;
use nativeview_svg_skia::SvgSkiaSystem;
use nativeview_tables::tables::{Accessibility, DebugId, Transform};
use nativeview_test_support::text::{TextScope, subtree_text};
use nativeview_text_input::TextInputEventBufExt as _;
use nativeview_text_input_skia::TextInputSkiaSystem;
use nativeview_ui::ThemeProvider;
use nativeview_ui::theme::Theme;
use nativeview_view::{IntoAnyView, ReactiveSurface, TraitScope};

use super::{Part, Place, grouped, view};

const COMPUTER: (f32, f32) = (1_280.0, 800.0);
const PHONE: (f32, f32) = (390.0, 844.0);

struct Desk {
    surface: ReactiveSurface,
    screen: SkiaBackend,
    now_us: u64,
}

impl Desk {
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, Theme::LIGHT, "en-US")
    }

    fn with(size: (f32, f32), theme: Theme, language: &'static str) -> Self {
        Self::on(size, theme, language, SafeAreaInsets::ZERO)
    }

    /// `edges` are not for people, because the notch or the home indicator is there.
    fn on((width, height): (f32, f32), theme: Theme, language: &'static str, edges: SafeAreaInsets) -> Self {
        let text = std::sync::Arc::new(CosmicTextEngine::new());
        let mut screen = SkiaBackend::with_layout_and_text_engine(TaffyStoreLayout::new(), text);
        screen.register_table_system(SvgSkiaSystem);
        screen.register_table_system(TextInputSkiaSystem::new());
        screen.set_viewport(SurfaceId::ROOT, Viewport { width, height, scale_factor: 2.0 });
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let view = ThemeProvider::builder().theme(theme).children(view()).build();
            let traits = TraitOverrides::new()
                .with::<Locale>(Locale::new(language))
                .with::<ContainerSize>(ContainerSize::new(width, height))
                .with::<SafeAreaInsets>(edges);
            TraitScope::new(traits, view.into_any_view())
        });
        let mut desk = Self { surface, screen, now_us: 1_000 };
        desk.wait(4);
        desk
    }

    /// Lets some frames of 16 milliseconds pass, and tells everything how large it is.
    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.now_us += 16_000;
            self.surface.tick(self.now_us / 1_000);
            self.surface.commit_to(FrameId(self.now_us / 16_000), &mut self.screen).expect("a frame");
            for turn in 0.. {
                assert!(turn < 16, "the layout goes back and forth");
                let mut batch = EventBatchBuf::new();
                let (at, store) = (TimestampUs(self.now_us), self.surface.store());
                self.screen.push_changed_layout_events(store, self.surface.last_changes(), SurfaceId::ROOT, at, &mut batch);
                if batch.is_empty() {
                    break;
                }
                self.surface.dispatch_events(batch.as_validated());
                self.now_us += 16_000;
                self.surface.commit_to(FrameId(self.now_us / 16_000), &mut self.screen).expect("a frame");
            }
        }
    }

    fn send(&mut self, fill: impl FnOnce(&mut EventBatchBuf, TimestampUs)) {
        self.now_us += 1_000;
        let mut batch = EventBatchBuf::new();
        fill(&mut batch, TimestampUs(self.now_us));
        self.surface.dispatch_events(batch.as_validated());
        // Long enough for a page to come in.
        self.wait(40);
    }

    /// What people see and can use with this id. A page that is kept for later is not there for them.
    fn find(&self, id: &str) -> Option<NodeId> {
        let store = self.surface.store();
        let mut nodes = vec![NodeId::ROOT];
        while let Some(node) = nodes.pop() {
            if store.try_row::<Accessibility>(node).is_some_and(|row| row.hidden()) {
                continue;
            }
            if store.try_row::<DebugId>(node).is_some_and(|row| row.test_id() == id) {
                return Some(node);
            }
            nodes.extend(store.children(node).iter().rev());
        }
        None
    }

    fn has(&self, id: &str) -> bool {
        self.find(id).is_some()
    }

    fn node(&self, id: &str) -> NodeId {
        self.find(id).unwrap_or_else(|| unreachable!("there is no {id}"))
    }

    fn rect(&self, id: &str) -> LayoutRect {
        self.screen.layout_of(self.node(id)).expect("a place on the screen")
    }

    fn text(&self, id: &str) -> String {
        subtree_text(self.surface.store(), self.node(id), TextScope::All)
    }

    fn press(&mut self, id: &str) {
        let node = self.node(id);
        self.send(|batch, at| batch.push_press_with_detail(SurfaceId::ROOT, node, at, 10.0, 10.0, 1));
    }

    /// Goes to a part of the CRM.
    fn go(&mut self, part: Part) {
        self.press(&format!("nv-tab-{}", part as usize));
    }

    /// The line of a record in a list, a gallery or on a board, by what it is called.
    fn line(&self, collection: &str, name: &str) -> String {
        let store = self.surface.store();
        let ids = (0..200).map(|at| format!("{collection}-line-{at}"));
        let mut named = ids.filter(|id| {
            let label = self.find(id).and_then(|node| store.try_row::<Accessibility>(node)).map(|row| row.label().to_owned());
            label.is_some_and(|label| label.split(',').next() == Some(name))
        });
        named.next().unwrap_or_else(|| unreachable!("there is no {name}"))
    }

    fn open(&mut self, collection: &str, name: &str) {
        let line = self.line(collection, name);
        self.press(&line);
    }

    /// The names of the fields on the page of a record, with their values.
    fn fields(&self) -> Vec<String> {
        let ids = (0..12).map(|at| format!("crm-details-line-{at}"));
        ids.filter(|id| self.has(id)).map(|id| self.text(&id)).collect()
    }

    /// Draws the screen into a file for people who want to look at it, if they say where.
    fn draw(&self, name: &str) {
        let Some(folder) = std::env::var_os("NV_DEMO_SHOTS") else { return };
        let viewport = self.screen.viewport();
        let size = |length: f32| (length * viewport.scale_factor) as u32;
        let mut pixels = PixelBuffer::new(size(viewport.width), size(viewport.height));
        self.screen.rasterize_with_store(self.surface.store(), &mut pixels, nativeview_abi::ColorRgba::WHITE);
        let bytes = pixels.pixels().iter().flat_map(|pixel| {
            let [_, red, green, blue] = pixel.to_be_bytes();
            [red, green, blue, 255]
        });
        let image = nativeview_golden::RgbaImage::from_rgba(pixels.width(), pixels.height(), bytes.collect()).expect("an image");
        let png = nativeview_golden::encode_png(image.view()).expect("a picture");
        std::fs::write(std::path::Path::new(&folder).join(format!("{name}.png")), png).expect("a file");
    }
}

#[test]
fn every_place_has_an_address() {
    for place in [
        Place::All(Part::Tasks),
        Place::All(Part::People),
        Place::Record { part: Part::Deals, id: "deals-03".to_owned(), is_full: false },
        Place::Record { part: Part::Companies, id: "companies-01".to_owned(), is_full: true },
    ] {
        assert_eq!(Place::parse_uri(&place.to_path()).as_ref(), Some(&place), "{}", place.to_path());
    }
    for wrong in ["/", "/nothing", "/history/1"] {
        assert_eq!(Place::parse_uri(wrong), None, "{wrong}");
    }
}

#[test]
fn numbers_have_a_comma_for_every_thousand() {
    let written = [0.0, 7.0, 999.0, 1_000.0, 121_250.0, 1_000_000.0, -4_500.0].map(grouped);
    assert_eq!(written, ["0", "7", "999", "1,000", "121,250", "1,000,000", "-4,500"]);
}

#[test]
fn tasks_stand_in_groups_by_when_they_are_due() {
    let mut desk = Desk::new(COMPUTER);
    desk.draw("crm-1-tasks");
    let says = desk.text("tasks-root");
    let places = ["Send the revised offer", "Today", "Call Ann about delivery", "Tomorrow", "Confirm the hotel room", "Renewal talk"]
        .map(|text| says.find(text).unwrap_or_else(|| unreachable!("{text} is not in {says}")));
    assert!(places.is_sorted(), "{says}");
    assert!(!says.contains("Check stock"), "it is done: {says}");

    // A task that is done leaves the list, and is with the others that are.
    let line = desk.line("tasks", "Call Ann about delivery");
    desk.press(&format!("{line}-check"));
    assert!(!desk.text("tasks-root").contains("Call Ann"), "{}", desk.text("tasks-root"));
    desk.press("crm-which-option-done");
    let says = desk.text("tasks-root");
    assert!(says.contains("Call Ann") && says.contains("Check stock") && !says.contains("Renewal talk"), "{says}");
}

#[test]
fn a_page_opens_beside_the_board_and_leads_to_others() {
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Deals);
    desk.draw("crm-2-deals");
    let whole = desk.rect("deals-root").width;
    desk.open("deals", "Bright Dairy 2027");
    desk.draw("crm-3-deal");
    // The board gives the page room, and stays.
    let (board, page) = (desk.rect("deals-root"), desk.rect("crm-page"));
    assert!(board.width < whole && page.x >= board.x + board.width - 1.0, "{board:?} {page:?}");
    assert!(page.width > 380.0, "{page:?}");
    let fields = desk.fields();
    assert!(fields.iter().any(|field| field.contains("Bright Dairy")), "{fields:?}");
    assert!(fields.iter().any(|field| field.contains("€121,250")), "{fields:?}");
    assert!(desk.text("crm-tasks").contains("Send the revised offer"));
    assert!(desk.text("crm-history").contains("They want delivery before May."));
    assert!(!desk.has("crm-back"), "the board is there");

    // Its company, and back again. The board stays all the time.
    let company = (0..8).map(|at| format!("crm-details-follow-{at}")).find(|id| desk.has(id)).expect("a link");
    desk.press(&company);
    assert!(desk.text("crm-page").contains("Lausanne"), "{}", desk.text("crm-page"));
    assert_eq!(desk.rect("deals-root"), board);
    desk.draw("crm-4-company");
    desk.press("crm-back");
    assert_eq!(desk.fields(), fields);

    // Another card takes the place of this page, and closing it leaves the board alone.
    desk.open("deals", "Harbour fleet");
    assert!(desk.text("crm-page").contains("The fleet grows to 60 lorries"));
    assert!(!desk.has("crm-back"));
    desk.press("crm-size");
    assert!(!desk.has("deals-root") && desk.rect("crm-page").width > whole - 1.0);
    desk.draw("crm-3-deal-full");
    let details = desk.rect("crm-details-root");
    assert!(details.width <= 760.0 && details.x > desk.rect("crm-page").x + 100.0, "it stands in the middle: {details:?}");
    desk.press("crm-size");
    assert_eq!(desk.rect("deals-root"), board);
    desk.press("crm-close");
    assert!(!desk.has("crm-page") && desk.rect("deals-root").width == whole);
}

#[test]
fn what_people_write_down_is_in_the_history_at_once() {
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Deals);
    desk.open("deals", "Alpine Outdoor shop");
    let write = |desk: &mut Desk, text: &str| {
        let field = desk.node("crm-note");
        desk.send(|batch, at| batch.push_text_change(SurfaceId::ROOT, field, at, text));
    };
    // An empty line is nothing to write down.
    write(&mut desk, "   ");
    desk.press("crm-note-call");
    assert!(!desk.has("history-line-1"));
    write(&mut desk, "Wants a second shop. ");
    desk.press("crm-note-call");
    let first = desk.text("history-line-0");
    assert!(first.contains("Wants a second shop.") && first.contains("Call"), "{first}");
    assert!(desk.text("history-line-1").contains("Wants to start small in spring."), "the latest comes first");
}

/// What has the whole window leads to what has it, too, and the list comes back beside it.
#[test]
fn a_page_with_the_whole_window_leads_to_another_one() {
    // Only the page with all records has a choice of layouts.
    let has_list = |desk: &Desk| desk.has("crm-layout");
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Deals);
    desk.open("deals", "Bright Dairy 2027");
    desk.press("crm-size");
    let page = desk.rect("crm-page");
    assert!(!has_list(&desk) && desk.text("crm-back") == "Deals");
    let company = (0..8).map(|at| format!("crm-details-follow-{at}")).find(|id| desk.has(id)).expect("a link");
    desk.press(&company);
    assert!(desk.text("crm-page").contains("Lausanne"));
    assert_eq!((has_list(&desk), desk.rect("crm-page")), (false, page));
    // Its deals and people do the same.
    desk.open("deals", "Bright Dairy 2027");
    assert_eq!((has_list(&desk), desk.rect("crm-page")), (false, page));
    desk.press("crm-size");
    assert!(has_list(&desk) && desk.rect("crm-page").width < page.width);
    desk.press("crm-back");
    assert!(desk.text("crm-page").contains("Lausanne") && !has_list(&desk));
    desk.press("crm-close");
    assert!(has_list(&desk) && !desk.has("crm-page"));
}

/// Nobody has set the filter that shows what belongs to a record, so nothing is said about one.
#[test]
fn a_deal_without_tasks_says_so_and_takes_one() {
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Deals);
    desk.open("deals", "Harbour cold store");
    assert!(desk.text("crm-tasks").contains("No tasks yet"), "{}", desk.text("crm-tasks"));
    desk.press("tasks-add");
    assert!(desk.has("tasks-line-0") && !desk.text("crm-tasks").contains("No tasks yet"));
}

/// There is a sidebar, but no room for a page beside the list. The page has what it needs to get back.
#[test]
fn on_a_small_tablet_a_page_covers_the_list() {
    let mut desk = Desk::new((744.0, 1_133.0));
    desk.go(Part::Companies);
    desk.open("companies", "Bright Dairy");
    desk.draw("crm-11-tablet-company");
    assert!(!desk.has("crm-layout") && !desk.has("crm-size") && !desk.has("crm-close"));
    let (sidebar, page) = (desk.rect("nv-tab-0"), desk.rect("crm-page"));
    assert!(page.width > 500.0 && page.x > sidebar.x + sidebar.width, "{sidebar:?} {page:?}");
    assert!(desk.has("crm-sections"));
    assert_eq!(desk.text("crm-back"), "Companies");
    desk.press("crm-back");
    assert!(desk.has("companies-root") && !desk.has("crm-page"));
}

/// Below another record, what people add belongs to it. That goes on when the page leads to it.
#[test]
fn a_new_task_belongs_to_the_deal_on_the_page() {
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Deals);
    desk.open("deals", "Night patrol app");
    desk.press("tasks-add");
    let node = desk.node("tasks-grid");
    desk.send(|batch, timestamp| {
        let key = KeyEventInput {
            surface: SurfaceId::ROOT, node, timestamp, key: "Escape", code: "Escape", flags: EventFlags::EMPTY, key_code: 0,
        };
        batch.push_key_down(key);
    });
    assert!(desk.has("tasks-line-1"), "{}", desk.text("crm-tasks"));
}

/// People go from part to part, and nothing at the top of the page moves.
#[test]
fn the_top_of_every_part_is_equally_high() {
    for size in [PHONE, COMPUTER] {
        let mut desk = Desk::new(size);
        let tops = Part::ALL.map(|part| {
            desk.go(part);
            let (switch, records) = (desk.rect("crm-layout"), desk.rect(&format!("{}-root", part.table())));
            (switch.y, switch.height, records.y)
        });
        assert_eq!(tops, [tops[0]; 4], "{size:?}");
    }
}

#[test]
fn on_a_phone_a_page_is_over_the_list() {
    let mut desk = Desk::new(PHONE);
    desk.draw("crm-5-phone-tasks");
    let bar = desk.rect("nv-tab-0");
    assert!(bar.y > 700.0, "the parts are at the bottom: {bar:?}");
    desk.go(Part::Deals);
    desk.draw("crm-6-phone-deals");
    desk.open("deals", "Alpine Outdoor shop");
    desk.draw("crm-7-phone-deal");
    let page = desk.rect("crm-page");
    assert_eq!((page.x, page.width), (0.0, PHONE.0));
    assert!(!desk.has("deals-root") && !desk.has("crm-size") && !desk.has("crm-close"));
    assert_eq!(desk.text("crm-back"), "Deals");
    // One section at a time.
    assert!(desk.has("crm-details-root") && !desk.has("crm-tasks") && !desk.has("crm-history"));
    desk.press("crm-sections-option-History");
    desk.draw("crm-8-phone-history");
    assert!(!desk.has("crm-details-root") && desk.text("crm-history").contains("Wants to start small"));
    desk.press("crm-back");
    assert!(desk.has("deals-root") && !desk.has("crm-page"));
}

/// A swipe on a line uncovers what is behind it, and does nothing else. The parts change by a tap on their bar.
#[test]
fn a_swipe_on_a_phone_belongs_to_the_line() {
    let mut desk = Desk::new(PHONE);
    for _again in 0..2 {
        desk.swipe("tasks-line-1-front", 300.0, 60.0);
        assert!(desk.has("tasks-root") && desk.is_aside("tasks-line-1-front"), "the parts stay where they are");
    }
    desk.swipe("tasks-line-1-front", 60.0, 300.0);
    assert!(desk.has("tasks-root") && !desk.is_aside("tasks-line-1-front"));
    desk.swipe("tasks-line-0", 300.0, 60.0);
    assert!(desk.has("tasks-root"), "there is nothing to uncover, and people stay too");
}

impl Desk {
    /// Whether a line is pulled aside.
    fn is_aside(&self, id: &str) -> bool {
        self.surface.store().try_row::<Transform>(self.node(id)).is_some_and(|row| row.translate_x() < -20.0)
    }

    /// Moves a finger sideways, from one place in a line to another.
    fn swipe(&mut self, id: &str, from: f32, to: f32) {
        use nativeview_abi::InteractionEvent::{PointerDown, PointerMove, PointerUp};
        let (node, y) = (self.node(id), self.rect(id).y + 20.0);
        let moves = (0..=6).map(|step| (PointerMove, from + (to - from) * step as f32 / 6.0));
        for (event, x) in [(PointerDown, from)].into_iter().chain(moves).chain([(PointerUp, to)]) {
            self.now_us += 16_000;
            let mut batch = EventBatchBuf::new();
            batch.push_pointer(PointerEventInput {
                surface: SurfaceId::ROOT,
                node,
                timestamp: TimestampUs(self.now_us),
                event,
                x,
                y,
                pointer_id: 1,
                buttons: u16::from(event != PointerUp),
                pointer_type: NV_POINTER_TYPE_TOUCH,
                primary: true,
                flags: EventFlags::CAPTURE.with_bubbles(true),
                norm: None,
            });
            self.surface.dispatch_events(batch.as_validated());
            self.surface.drain_pointer_capture_requests(&mut |_| ());
            self.wait(1);
        }
        self.wait(60);
    }
}

/// On a large phone, a field is wider than its menu wants to be. The menu gets as wide, and so do its choices. In a low window,
/// they scroll to the last one.
#[test]
fn the_choices_of_a_field_fill_its_menu() {
    for height in [912.0, 330.0] {
        let mut desk = Desk::new((420.0, height));
        desk.go(Part::Deals);
        desk.open("deals", "Alpine Outdoor shop");
        let mut lines = (0..12).map(|at| format!("crm-details-line-{at}")).filter(|id| desk.has(id));
        let stage = lines.find(|id| desk.text(id).contains("Stage")).expect("the stage of the deal");
        desk.press(&stage);
        desk.draw(&format!("crm-12-stage-{height}"));
        let menu = desk.screen.layout_tree().scene().open_overlays().last().copied().expect("the menu is open");
        let id = desk.surface.store().row::<DebugId>(menu.node).test_id().to_owned();
        let anchor = desk.rect(id.strip_suffix("-menu").expect("the menu of an editor"));
        assert_eq!((menu.origin_x, menu.width), (anchor.x, anchor.width), "in a window {height} high");
        assert!(menu.origin_y >= 0.0 && menu.origin_y + menu.height <= height, "{menu:?} in a window {height} high");

        let id = id.replace("-menu", "-list");
        let (list, row) = (desk.rect(&id), desk.rect(&format!("{id}-0")));
        let edge = list.x - desk.screen.layout_of(menu.node).expect("the menu").x;
        assert!((1.0..12.0).contains(&edge), "{list:?} in {menu:?}");
        assert_eq!([list.width, row.width], [menu.width - 2.0 * edge; 2], "in a window {height} high");
        let node = desk.node(&id);
        let (_, reach) = desk.screen.set_scroll_offset(desk.surface.store(), node, 0.0, f32::MAX);
        assert_eq!(reach > 0.0, height < 400.0, "they scroll in a window {height} high");
        desk.wait(4);
        desk.draw(&format!("crm-12-stage-{height}-end"));
        let last = desk.node(&format!("{id}-4"));
        let last = desk.screen.layout_tree().scene().visual_rect_of(desk.surface.store(), last).expect("the last choice");
        let end = menu.origin_y + menu.height;
        assert!((end - 12.0..end).contains(&(last.y + last.height)), "{last:?} in {menu:?}");
    }
}

/// People go down a list, open something, and come back to where they were.
#[test]
fn a_list_is_where_people_left_it() {
    let mut desk = Desk::new((PHONE.0, 600.0));
    let list = desk.node("tasks-grid");
    let by = desk.screen.set_scroll_offset(desk.surface.store(), list, 0.0, 300.0);
    assert!(by.1 > 200.0, "there is more than fits: {by:?}");
    desk.send(|batch, timestamp| {
        batch.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT, node: list, timestamp, x: 0.0, y: by.1, content_width: PHONE.0, content_height: 1_000.0,
        });
    });
    desk.open("tasks", "Ask for floor plans");
    assert!(desk.has("crm-page") && !desk.has("tasks-grid"));
    // The router takes the list away as soon as the page above it has come in fully.
    desk.wait(200);
    assert!(!desk.surface.store().is_live(list));
    desk.press("crm-back");
    assert_eq!(desk.screen.scroll_offset(desk.node("tasks-grid")), by);
    desk.draw("crm-11-back");
}

/// A part stays as people left it.
#[test]
fn people_find_a_part_as_they_left_it() {
    let mut desk = Desk::new(COMPUTER);
    desk.go(Part::Companies);
    desk.draw("crm-9-companies");
    desk.press("crm-layout-option-table");
    assert!(desk.has("companies-table"));
    desk.open_first("companies");
    desk.go(Part::People);
    desk.draw("crm-10-people");
    desk.go(Part::Companies);
    assert!(desk.has("companies-table") && desk.has("crm-page"));
}

impl Desk {
    /// Opens the first record of a table with the keys.
    fn open_first(&mut self, collection: &str) {
        let node = self.node(&format!("{collection}-body"));
        for key in ["ArrowDown", " "] {
            self.send(|batch, timestamp| {
                batch.push_key_down(KeyEventInput {
                    surface: SurfaceId::ROOT, node, timestamp, key, code: key, flags: EventFlags::EMPTY, key_code: 0,
                });
            });
        }
    }
}

/// Nothing leaves its place on any screen, in both directions and themes.
#[test]
fn every_part_fits_every_screen() {
    for (size, theme, language) in [
        (COMPUTER, Theme::DARK, "en-US"),
        ((920.0, 560.0), Theme::LIGHT, "ar"),
        ((744.0, 1_133.0), Theme::LIGHT, "en-US"),
        (PHONE, Theme::DARK, "ar"),
        ((320.0, 568.0), Theme::LIGHT, "en-US"),
        ((844.0, 390.0), Theme::LIGHT, "en-US"),
    ] {
        let mut desk = Desk::with(size, theme, language);
        for part in Part::ALL {
            desk.go(part);
            desk.draw(&format!("crm-{}x{}-{}", size.0, size.1, part.table()));
            let root = desk.rect(&format!("{}-root", part.table()));
            assert!(root.x >= 0.0 && root.x + root.width <= size.0 + 0.5, "{part:?} {size:?} {root:?}");
            assert!(root.y >= 0.0 && root.y + root.height <= size.1 + 0.5 && root.height > 120.0, "{part:?} {size:?} {root:?}");
            // The name of the part is where people begin to read, and the ways to look at it are at the other end. If there
            // is no room for them there, they are below the name.
            let switch = desk.rect("crm-layout");
            assert!(switch.x >= 0.0 && switch.x + switch.width <= size.0 && switch.width >= 200.0, "{part:?} {size:?} {switch:?}");
            let middle = root.x + root.width / 2.0;
            let is_at_the_end = if language == "ar" { switch.x + switch.width < middle } else { switch.x > middle };
            assert!(is_at_the_end || switch.width > root.width - 40.0, "{part:?} {size:?} {switch:?} {root:?}");
        }
    }
}

/// The background goes to every edge. What people read and press stays away from the notch and the home indicator, and
/// nothing leaves room for them where something else stands.
#[test]
fn a_phone_with_a_notch_shows_everything() {
    for language in ["en-US", "ar"] {
        let is_rtl = language == "ar";
        let mut desk = Desk::on(PHONE, Theme::LIGHT, language, SafeAreaInsets::new(59.0, 0.0, 34.0, 0.0));
        assert!(desk.rect("crm-layout").y >= 59.0 && desk.rect("crm-tasks").y == 0.0);
        let (tab, root) = (desk.rect("nv-tab-0"), desk.rect("tasks-root"));
        assert!(tab.y + tab.height <= PHONE.1 - 34.0, "{tab:?}");
        assert!((0.0..8.0).contains(&(tab.y - root.y - root.height)), "the list goes down to the bar: {root:?} {tab:?}");
        desk.go(Part::Deals);
        desk.open("deals", "Alpine Outdoor shop");
        assert!(desk.rect("crm-back").y >= 59.0 && desk.rect("crm-page").y == 0.0);

        // Held sideways, the parts are at the side, and the notch can be at either one.
        let size = (932.0, 430.0);
        let mut desk = Desk::on(size, Theme::LIGHT, language, SafeAreaInsets::new(0.0, 59.0, 21.0, 59.0));
        desk.go(Part::Deals);
        desk.draw(&format!("crm-notch-{language}"));
        let from_start = |rect: LayoutRect| if is_rtl { size.0 - rect.x - rect.width } else { rect.x };
        let to_end = |rect: LayoutRect| size.0 - from_start(rect) - rect.width;
        let (tab, root) = (desk.rect("nv-tab-0"), desk.rect("deals-root"));
        assert!((59.0..90.0).contains(&from_start(tab)), "{language} {tab:?}");
        let (tabs, page) = (desk.rect("nv-tab-list"), desk.rect("crm-deals"));
        assert!((0.0..=16.0).contains(&(from_start(page) - from_start(tabs) - tabs.width)), "{language} {tabs:?} {page:?}");
        assert_eq!((from_start(root), to_end(root)), (from_start(page), 0.0), "{language} {root:?} {page:?}");
        assert_eq!((to_end(page), page.height, root.y + root.height), (0.0, size.1, size.1), "{language} {root:?}");
        assert!(to_end(desk.rect("crm-layout")) >= 59.0, "{language}");
        // The lines of a list reach the edge as well, and what they say does not.
        desk.go(Part::Tasks);
        desk.draw(&format!("crm-notch-list-{language}"));
        let line = desk.rect("tasks-line-1");
        assert_eq!((from_start(line), to_end(line)), (from_start(desk.rect("crm-tasks")), 0.0), "{language} {line:?}");
    }
}
