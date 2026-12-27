//! What a screen reader hears of a window: the scene its surface gives (`mochi_ui::aloud`), as UI Automation.
//!
//! Windows asks from threads of its own at any time. It is answered from the last scene, so nobody waits for the
//! window; what a reader wants done waits for the window (`Window::take_act`). Nothing is made before the first question.

// Windows' own names, matched on below.
#![allow(non_upper_case_globals)]

use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use mochi_ui::aloud::{Act, Node, Role, Scene, WINDOW};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{BOOL, BSTR, Error, HRESULT, IUnknown, IUnknownImpl, Interface, PCWSTR, Result, implement};

use crate::window::WM_READER;

/// The node with this id and its index.
fn at(scene: &Scene, id: u64) -> Option<(usize, &Node)> {
    scene.nodes.iter().enumerate().find(|(_, node)| node.id == id)
}

fn children(scene: &Scene, parent: usize) -> impl DoubleEndedIterator<Item = &Node> {
    scene.nodes.iter().skip(1).filter(move |node| node.parent == parent)
}

struct Shared {
    window: isize,
    scene: Mutex<Scene>,
    /// What readers want done, until the window takes it.
    acts: Mutex<VecDeque<(u64, Act)>>,
}

impl Shared {
    fn scene(&self) -> MutexGuard<'_, Scene> {
        // Whoever panicked while holding it had only read.
        self.scene.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn window(&self) -> HWND {
        HWND(self.window as _)
    }
}

/// What has changed for a reader to say.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Focus(u64),
    /// Chosen alone, too, or no longer.
    Chosen(u64),
    Added(u64),
    Removed(u64),
    /// Too much of what is in this list was chosen or not to name each.
    ManyChosen(u64),
    /// Other things are in it now.
    Inside(u64),
    Text(u64, String),
    Name(u64, String),
    /// A switch was pressed.
    Turned(u64, bool),
    Level(u64, f64),
    Say(String),
}

/// More changes of what is chosen than this are told as one.
const MANY: usize = 20;

fn changes(old: &Scene, new: &Scene) -> Vec<Change> {
    let before: HashMap<u64, &Node> = old.nodes.iter().map(|node| (node.id, node)).collect();
    let mut out = Vec::new();
    for (i, node) in new.nodes.iter().enumerate() {
        let Some(was) = before.get(&node.id) else { continue };
        if node.text != was.text
            && let Some(text) = &node.text
        {
            out.push(Change::Text(node.id, text.clone()));
        }
        // Only what somebody is on: a clock that goes on is not to be heard all the time.
        if node.name != was.name && new.focus == Some(node.id) && node.role != Role::Window {
            out.push(Change::Name(node.id, node.name.clone()));
        }
        if let (Role::Button, Some(on)) = (node.role, node.chosen)
            && was.chosen == Some(!on)
        {
            out.push(Change::Turned(node.id, on));
        }
        if let Some(level) = node.level
            && was.level != node.level
        {
            out.push(Change::Level(node.id, level));
        }
        let index = old.nodes.iter().position(|old| old.id == node.id).unwrap_or(0);
        if !children(new, i).map(|node| node.id).eq(children(old, index).map(|node| node.id)) {
            out.push(Change::Inside(node.id));
        }
        if !matches!(node.role, Role::List | Role::Tabs) {
            continue;
        }
        let before = &before;
        let turned = |to: bool| {
            let is = move |node: &&Node| node.chosen == Some(to);
            children(new, i)
                .filter(is)
                .filter(move |node| before.get(&node.id).is_some_and(|was| was.chosen == Some(!to)))
        };
        let (added, removed) = (turned(true).count(), turned(false).count());
        if added + removed > MANY {
            out.push(Change::ManyChosen(node.id));
        } else if added == 1 && children(new, i).filter(|node| node.chosen == Some(true)).count() == 1 {
            out.extend(turned(true).map(|node| Change::Chosen(node.id)));
        } else {
            out.extend(turned(true).map(|node| Change::Added(node.id)));
            out.extend(turned(false).map(|node| Change::Removed(node.id)));
        }
    }
    // Last, when all else is known.
    if let Some(focus) = new.focus.filter(|_| new.focus != old.focus) {
        out.push(Change::Focus(focus));
    }
    out
}

/// Gives a window's scenes to readers. Belongs to the window, on its thread.
pub(crate) struct Reader {
    shared: Arc<Shared>,
    asked: Cell<bool>,
    /// To the thread that tells what changed, which may have to wait for the reader.
    tell: OnceCell<Sender<Vec<Change>>>,
}

impl Reader {
    /// For the window with this title, about which nothing more is known yet.
    pub fn new(window: HWND, title: &str) -> Self {
        let scene = Mutex::new(Scene::window(title));
        let shared = Shared { window: window.0 as isize, scene, acts: Mutex::default() };
        Self { shared: Arc::new(shared), asked: Cell::new(false), tell: OnceCell::new() }
    }

    /// Whether anybody has asked yet. Until then nobody needs a scene.
    pub fn is_asked(&self) -> bool {
        self.asked.get()
    }

    /// Notes that somebody asks; true for the first time.
    pub fn ask(&self) -> bool {
        !self.asked.replace(true)
    }

    /// Answers WM_GETOBJECT.
    pub fn answer(&self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let root: IRawElementProviderSimple = Element { shared: self.shared.clone(), id: WINDOW }.into();
        unsafe { UiaReturnRawElementProvider(self.shared.window(), wparam, lparam, &root) }
    }

    /// Lets Windows forget what it holds of the window, which is going.
    pub fn forget(&self) {
        if self.is_asked() {
            unsafe { UiaReturnRawElementProvider(self.shared.window(), WPARAM(0), LPARAM(0), None) };
        }
    }

    /// The window is like this now.
    pub fn show(&self, scene: Scene) {
        let told = {
            let mut old = self.shared.scene();
            let told = if *old == scene { Vec::new() } else { changes(&old, &scene) };
            *old = scene;
            told
        };
        self.tell(told);
    }

    /// Has `text` read out as it is, whether or not anybody has asked about the window.
    pub fn say(&self, text: String) {
        self.tell(vec![Change::Say(text)]);
    }

    fn tell(&self, told: Vec<Change>) {
        if told.is_empty() || !unsafe { UiaClientsAreListening() }.as_bool() {
            return;
        }
        let tell = self.tell.get_or_init(|| {
            let (tx, rx) = channel();
            let shared = self.shared.clone();
            // Without the thread a reader still finds everything, but is not told.
            let _ = std::thread::Builder::new().name("mochi-reader".into()).spawn(move || tell_all(&shared, &rx));
            tx
        });
        let _ = tell.send(told);
    }

    pub fn take_act(&self) -> Option<(u64, Act)> {
        self.shared.acts.lock().unwrap_or_else(PoisonError::into_inner).pop_front()
    }
}

/// Whether WM_GETOBJECT asks for UI Automation.
pub(crate) fn is_question(lparam: LPARAM) -> bool {
    lparam.0 as i32 == UiaRootObjectId
}

fn tell_all(shared: &Arc<Shared>, changes: &Receiver<Vec<Change>>) {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    for change in changes.iter().flatten() {
        // A reader that has gone is no reason to stop.
        let _ = tell(shared, change);
    }
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
}

fn tell(shared: &Arc<Shared>, change: Change) -> Result<()> {
    let element = |id: u64| -> IRawElementProviderSimple { Element { shared: shared.clone(), id }.into() };
    let event = |id: u64, event| unsafe { UiaRaiseAutomationEvent(&element(id), event) };
    match change {
        Change::Focus(id) => event(id, UIA_AutomationFocusChangedEventId),
        Change::Chosen(id) => event(id, UIA_SelectionItem_ElementSelectedEventId),
        Change::Added(id) => event(id, UIA_SelectionItem_ElementAddedToSelectionEventId),
        Change::Removed(id) => event(id, UIA_SelectionItem_ElementRemovedFromSelectionEventId),
        Change::ManyChosen(id) => event(id, UIA_Selection_InvalidatedEventId),
        Change::Inside(id) => {
            let mut runtime = runtime_id(id);
            let (at, len) = (runtime.as_mut_ptr(), runtime.len() as i32);
            // SAFETY: `at` points to `len` numbers, which are only read.
            unsafe { UiaRaiseStructureChangedEvent(&element(id), StructureChangeType_ChildrenInvalidated, at, len) }
        }
        Change::Text(id, text) => {
            let (old, new) = (VARIANT::default(), VARIANT::from(text.as_str()));
            unsafe { UiaRaiseAutomationPropertyChangedEvent(&element(id), UIA_ValueValuePropertyId, &old, &new) }
        }
        Change::Name(id, name) => {
            let (old, new) = (VARIANT::default(), VARIANT::from(name.as_str()));
            unsafe { UiaRaiseAutomationPropertyChangedEvent(&element(id), UIA_NamePropertyId, &old, &new) }
        }
        Change::Turned(id, on) => {
            let (old, new) = (VARIANT::from(toggle(!on).0), VARIANT::from(toggle(on).0));
            unsafe { UiaRaiseAutomationPropertyChangedEvent(&element(id), UIA_ToggleToggleStatePropertyId, &old, &new) }
        }
        Change::Level(id, level) => {
            let (old, new) = (VARIANT::default(), VARIANT::from(level));
            unsafe { UiaRaiseAutomationPropertyChangedEvent(&element(id), UIA_RangeValueValuePropertyId, &old, &new) }
        }
        Change::Say(text) => {
            let (kind, now) = (NotificationKind_Other, NotificationProcessing_MostRecent);
            unsafe { UiaRaiseNotificationEvent(&element(WINDOW), kind, now, &BSTR::from(text), &BSTR::from("mochi")) }
        }
    }
}

/// A node as UI Automation sees it. It outlives the node: then everything asked of it fails.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    ISelectionProvider,
    ISelectionItemProvider,
    IScrollItemProvider,
    IScrollProvider,
    IValueProvider,
    IToggleProvider,
    IRangeValueProvider
)]
struct Element {
    shared: Arc<Shared>,
    id: u64,
}

fn toggle(on: bool) -> ToggleState {
    if on { ToggleState_On } else { ToggleState_Off }
}

fn runtime_id(id: u64) -> [i32; 3] {
    [UiaAppendRuntimeId as i32, (id >> 32) as i32, id as i32]
}

fn gone() -> Error {
    Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

impl Element {
    fn read<T>(&self, read: impl FnOnce(&Scene, usize, &Node) -> T) -> Result<T> {
        let scene = self.shared.scene();
        let (index, node) = at(&scene, self.id).ok_or_else(gone)?;
        Ok(read(&scene, index, node))
    }

    fn other(&self, id: u64) -> Self {
        Self { shared: self.shared.clone(), id }
    }

    /// Hands `act` to the window, if the node is still there and takes such.
    fn act(&self, act: Act) -> Result<()> {
        if self.read(|_, _, node| node.disabled)? {
            return Err(Error::from_hresult(HRESULT(UIA_E_ELEMENTNOTENABLED as i32)));
        }
        self.shared.acts.lock().unwrap_or_else(PoisonError::into_inner).push_back((self.id, act));
        unsafe { PostMessageW(Some(self.shared.window()), WM_READER, WPARAM(0), LPARAM(0)) }
    }
}

// An empty error stands for no element or value, which is an answer too.

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let node = self.read(|_, _, node| node.clone())?;
        match pattern {
            UIA_TogglePatternId if node.role == Role::Button && node.chosen.is_some() => {
                self.to_interface::<IToggleProvider>().cast()
            }
            UIA_RangeValuePatternId if node.level.is_some() => self.to_interface::<IRangeValueProvider>().cast(),
            UIA_InvokePatternId if node.acts => self.to_interface::<IInvokeProvider>().cast(),
            UIA_SelectionPatternId if matches!(node.role, Role::List | Role::Tabs) => {
                self.to_interface::<ISelectionProvider>().cast()
            }
            UIA_SelectionItemPatternId if node.role != Role::Button && node.chosen.is_some() => {
                self.to_interface::<ISelectionItemProvider>().cast()
            }
            UIA_ScrollItemPatternId if node.role == Role::Item => self.to_interface::<IScrollItemProvider>().cast(),
            UIA_ScrollPatternId if node.scroll.is_some() => self.to_interface::<IScrollProvider>().cast(),
            UIA_ValuePatternId if node.text.is_some() => self.to_interface::<IValueProvider>().cast(),
            _ => Err(Error::empty()),
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        self.read(|scene, index, node| match property {
            UIA_NamePropertyId => node.name.as_str().into(),
            UIA_HelpTextPropertyId if !node.help.is_empty() => node.help.as_str().into(),
            UIA_ControlTypePropertyId => match node.role {
                Role::Window => UIA_WindowControlTypeId,
                Role::Group => UIA_GroupControlTypeId,
                Role::Button => UIA_ButtonControlTypeId,
                Role::Heading => UIA_HeaderItemControlTypeId,
                Role::Field => UIA_EditControlTypeId,
                Role::Slider => UIA_SliderControlTypeId,
                Role::List => UIA_ListControlTypeId,
                Role::Item => UIA_ListItemControlTypeId,
                Role::Tabs => UIA_TabControlTypeId,
                Role::Tab => UIA_TabItemControlTypeId,
                Role::Text => UIA_TextControlTypeId,
            }
            .0
            .into(),
            UIA_IsEnabledPropertyId => (!node.disabled).into(),
            UIA_IsKeyboardFocusablePropertyId => node.focusable.into(),
            UIA_HasKeyboardFocusPropertyId => (scene.focus == Some(node.id)).into(),
            UIA_IsOffscreenPropertyId => {
                // Some surfaces draw no list or field of their own, though what is in it shows.
                let drawn = !matches!(node.role, Role::Field | Role::List | Role::Tabs | Role::Group);
                (index > 0 && drawn && node.rect.is_none()).into()
            }
            UIA_PositionInSetPropertyId if node.place.is_some() => node.place.map_or(0, |(at, _)| at as i32).into(),
            UIA_SizeOfSetPropertyId if node.place.is_some() => node.place.map_or(0, |(_, of)| of as i32).into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        if self.read(|_, index, _| index)? > 0 {
            return Err(Error::empty());
        }
        unsafe { UiaHostProviderFromHwnd(self.shared.window()) }
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let to = self.read(|scene, index, node| {
            let mut beside = children(scene, node.parent).map(|node| node.id);
            match direction {
                // What is around the window is Windows' business.
                NavigateDirection_FirstChild => children(scene, index).next().map(|node| node.id),
                NavigateDirection_LastChild => children(scene, index).next_back().map(|node| node.id),
                _ if index == 0 => None,
                NavigateDirection_Parent => scene.nodes.get(node.parent).map(|node| node.id),
                NavigateDirection_NextSibling => beside.skip_while(|&id| id != node.id).nth(1),
                NavigateDirection_PreviousSibling => {
                    let at = beside.position(|id| id == node.id)?;
                    children(scene, node.parent).nth(at.checked_sub(1)?).map(|node| node.id)
                }
                _ => None,
            }
        })?;
        to.map(|id| self.other(id).into()).ok_or_else(Error::empty)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // The window has one of Windows' own.
        if self.read(|_, index, _| index)? == 0 {
            return Ok(std::ptr::null_mut());
        }
        let id = runtime_id(self.id);
        // SAFETY: a vector of as many numbers as are put into it; the caller frees it.
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, id.len() as u32);
            for (i, number) in (0i32..).zip(&id) {
                SafeArrayPutElement(array, &i, std::ptr::from_ref(number).cast())?;
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let Some([left, top, width, height]) = self.read(|_, _, node| node.rect)? else {
            return Ok(UiaRect::default());
        };
        let mut corner = POINT::default();
        unsafe { ClientToScreen(self.shared.window(), &mut corner) }.ok()?;
        Ok(UiaRect { left: left + f64::from(corner.x), top: top + f64::from(corner.y), width, height })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        self.act(Act::Focus)
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.other(WINDOW).into())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let mut point = POINT { x: x as i32, y: y as i32 };
        unsafe { ScreenToClient(self.shared.window(), &mut point) }.ok()?;
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        let over = |[left, top, width, height]: [f64; 4]| {
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        // What is in something comes after it, and what lies over something else too.
        let scene = self.shared.scene();
        let found = scene.nodes.iter().rev().find(|node| node.rect.is_some_and(over)).map(|node| node.id);
        found.map(|id| self.other(id).into()).ok_or_else(Error::empty)
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let focus = self.shared.scene().focus;
        focus.map(|id| self.other(id).into()).ok_or_else(Error::empty)
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    fn Invoke(&self) -> Result<()> {
        self.act(Act::Do)
    }
}

impl ISelectionProvider_Impl for Element_Impl {
    fn GetSelection(&self) -> Result<*mut SAFEARRAY> {
        let chosen: Vec<u64> = self.read(|scene, index, _| {
            children(scene, index).filter(|node| node.chosen == Some(true)).map(|node| node.id).collect()
        })?;
        // SAFETY: a vector of as many elements as are put into it, each of which it holds itself; the caller frees it.
        unsafe {
            let array = SafeArrayCreateVector(VT_UNKNOWN, 0, chosen.len() as u32);
            for (i, id) in (0i32..).zip(chosen) {
                let element: IRawElementProviderSimple = self.other(id).into();
                SafeArrayPutElement(array, &i, element.as_raw())?;
            }
            Ok(array)
        }
    }

    fn CanSelectMultiple(&self) -> Result<BOOL> {
        self.read(|_, _, node| (node.role == Role::List).into())
    }

    fn IsSelectionRequired(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl ISelectionItemProvider_Impl for Element_Impl {
    fn Select(&self) -> Result<()> {
        self.act(Act::Choose)
    }

    fn AddToSelection(&self) -> Result<()> {
        self.act(Act::Add)
    }

    fn RemoveFromSelection(&self) -> Result<()> {
        self.act(Act::Remove)
    }

    fn IsSelected(&self) -> Result<BOOL> {
        self.read(|_, _, node| (node.chosen == Some(true)).into())
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple> {
        let list = self.read(|scene, _, node| scene.nodes.get(node.parent).map(|node| node.id))?;
        list.map(|id| self.other(id).into()).ok_or_else(gone)
    }
}

impl IScrollItemProvider_Impl for Element_Impl {
    fn ScrollIntoView(&self) -> Result<()> {
        self.act(Act::Show)
    }
}

impl IScrollProvider_Impl for Element_Impl {
    fn Scroll(&self, _: ScrollAmount, down: ScrollAmount) -> Result<()> {
        match down {
            ScrollAmount_LargeDecrement => self.act(Act::Page(false)),
            ScrollAmount_LargeIncrement => self.act(Act::Page(true)),
            ScrollAmount_SmallDecrement => self.act(Act::Step(false)),
            ScrollAmount_SmallIncrement => self.act(Act::Step(true)),
            _ => Ok(()),
        }
    }

    fn SetScrollPercent(&self, _: f64, down: f64) -> Result<()> {
        // Below 0 means leaving it as it is.
        if (0.0..=100.0).contains(&down) { self.act(Act::ScrollTo(down)) } else { Ok(()) }
    }

    fn HorizontalScrollPercent(&self) -> Result<f64> {
        Ok(UIA_ScrollPatternNoScroll)
    }

    fn VerticalScrollPercent(&self) -> Result<f64> {
        self.read(|_, _, node| node.scroll.map_or(UIA_ScrollPatternNoScroll, |(at, _)| at))
    }

    fn HorizontalViewSize(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn VerticalViewSize(&self) -> Result<f64> {
        self.read(|_, _, node| node.scroll.map_or(100.0, |(_, seen)| seen))
    }

    fn HorizontallyScrollable(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn VerticallyScrollable(&self) -> Result<BOOL> {
        self.read(|_, _, node| node.scroll.is_some().into())
    }
}

impl IValueProvider_Impl for Element_Impl {
    fn SetValue(&self, text: &PCWSTR) -> Result<()> {
        // SAFETY: UI Automation passes a text ending in 0.
        self.act(Act::Type(unsafe { text.to_string() }?))
    }

    fn Value(&self) -> Result<BSTR> {
        self.read(|_, _, node| BSTR::from(node.text.as_deref().unwrap_or_default()))
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl IToggleProvider_Impl for Element_Impl {
    fn Toggle(&self) -> Result<()> {
        self.act(Act::Do)
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        self.read(|_, _, node| toggle(node.chosen == Some(true)))
    }
}

/// Percent.
impl IRangeValueProvider_Impl for Element_Impl {
    fn SetValue(&self, percent: f64) -> Result<()> {
        self.act(Act::Set(percent))
    }

    fn Value(&self) -> Result<f64> {
        self.read(|_, _, node| node.level.unwrap_or_default())
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        Ok(false.into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(100.0)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(0.0)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(10.0)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(5.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::{self, Window, WindowEvent, WindowKind, WindowSpec};
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

    fn node(id: u64, parent: usize, role: Role, name: &str) -> Node {
        Node { id, parent, role, name: name.into(), rect: Some([id as f64, 10.0, 5.0, 5.0]), ..Node::default() }
    }

    fn scene() -> Scene {
        let item = |id, name: &str, chosen| Node {
            chosen: Some(chosen),
            acts: true,
            place: Some((id as usize - 2, 50)),
            ..node(id, 1, Role::Item, name)
        };
        let nodes = vec![
            node(1, 0, Role::Window, "Files"),
            Node { scroll: Some((25.0, 50.0)), ..node(2, 0, Role::List, "Kyoto") },
            item(3, "a", false),
            item(4, "b", true),
            Node { text: Some("C:\\".into()), ..node(9, 0, Role::Field, "Path") },
            Node { level: Some(40.0), ..node(10, 0, Role::Slider, "Volume") },
            Node { chosen: Some(true), acts: true, ..node(11, 0, Role::Button, "Wi-Fi") },
        ];
        Scene { nodes, focus: Some(4) }
    }

    #[test]
    fn a_reader_is_told_what_changed_and_the_keyboard_last() {
        let old = scene();
        assert_eq!(changes(&old, &old), []);
        let mut new = scene();
        new.nodes[2].chosen = Some(true);
        new.nodes[3].chosen = Some(false);
        new.nodes[4].text = Some("D:\\".into());
        new.nodes[5].level = Some(45.0);
        new.nodes[6].chosen = Some(false);
        new.focus = Some(3);
        let text = Change::Text(9, "D:\\".into());
        let (level, turned) = (Change::Level(10, 45.0), Change::Turned(11, false));
        assert_eq!(changes(&old, &new), [Change::Chosen(3), text, level, turned, Change::Focus(3)]);
        new = scene();
        for at in [3, 4] {
            new.nodes[at].name = "c".into();
        }
        assert_eq!(changes(&old, &new), [Change::Name(4, "c".into())], "only of what has the keyboard");
        new = scene();
        new.nodes[2].chosen = Some(true);
        assert_eq!(changes(&old, &new), [Change::Added(3)]);
        new.nodes.remove(3);
        new.focus = None;
        assert_eq!(changes(&old, &new), [Change::Inside(2), Change::Chosen(3)], "nobody hears of a window behind");
        let many = |chosen| {
            let mut scene = scene();
            scene.nodes.truncate(2);
            scene.nodes.extend((100..200).map(|id| Node { chosen: Some(chosen), ..node(id, 1, Role::Item, "x") }));
            scene
        };
        assert_eq!(changes(&many(false), &many(true)), [Change::ManyChosen(2)]);
    }

    /// The question a real reader asks, from another thread, of a real window.
    #[test]
    fn windows_finds_everything_and_acts_arrive() {
        let (tx, rx) = sync_channel(1);
        let (acts_tx, acts) = channel();
        let thread = std::thread::spawn(move || {
            let place = mochi_core::geometry::Rect::new(50, 60, 300, 200);
            let spec = WindowSpec { title: "Files", kind: WindowKind::Normal, rect: place };
            let handler = move |window: Window, event| match event {
                WindowEvent::Reader => {
                    window.tell(scene);
                    while let Some(act) = window.take_act() {
                        acts_tx.send(act).unwrap();
                    }
                }
                WindowEvent::CloseRequested => {
                    window.destroy();
                    window::quit();
                }
                _ => {}
            };
            let window = Window::create(&spec, handler).unwrap();
            window.tell(|| panic!("nobody has asked"));
            tx.send(window.id().raw()).unwrap();
            window::run_message_loop();
            assert_eq!(window.take_act(), None, "the window is gone");
        });
        let window = HWND(rx.recv().unwrap() as _);
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let client: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
            let root = client.ElementFromHandle(window).unwrap();
            let name = |id: &str| {
                let is = client.CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(id)).unwrap();
                root.FindFirst(TreeScope_Descendants, &is).unwrap()
            };
            let (list, b) = (name("Kyoto"), name("b"));
            assert_eq!(list.CurrentControlType().unwrap(), UIA_ListControlTypeId);
            let all = list.FindAll(TreeScope_Children, &client.CreateTrueCondition().unwrap()).unwrap();
            assert_eq!(all.Length().unwrap(), 2);
            assert_eq!(all.GetElement(1).unwrap().CurrentName().unwrap(), "b");
            let mut corner = POINT::default();
            assert!(ClientToScreen(window, &mut corner).as_bool());
            let rect = b.CurrentBoundingRectangle().unwrap();
            assert_eq!((rect.left - corner.x, rect.top - corner.y, rect.right - rect.left), (4, 10, 5));
            let number = |property| i32::try_from(&b.GetCurrentPropertyValue(property).unwrap()).unwrap();
            assert_eq!((number(UIA_PositionInSetPropertyId), number(UIA_SizeOfSetPropertyId)), (2, 50));

            let chosen: IUIAutomationSelectionPattern = list.GetCurrentPatternAs(UIA_SelectionPatternId).unwrap();
            let chosen = chosen.GetCurrentSelection().unwrap();
            assert_eq!(chosen.Length().unwrap(), 1);
            assert_eq!(chosen.GetElement(0).unwrap().CurrentName().unwrap(), "b");
            let scroll: IUIAutomationScrollPattern = list.GetCurrentPatternAs(UIA_ScrollPatternId).unwrap();
            assert_eq!(scroll.CurrentVerticalScrollPercent().unwrap(), 25.0);
            let value: IUIAutomationValuePattern = name("Path").GetCurrentPatternAs(UIA_ValuePatternId).unwrap();
            assert_eq!(value.CurrentValue().unwrap(), "C:\\");

            value.SetValue(&BSTR::from("D:\\")).unwrap();
            let slider: IUIAutomationRangeValuePattern =
                name("Volume").GetCurrentPatternAs(UIA_RangeValuePatternId).unwrap();
            assert_eq!(slider.CurrentValue().unwrap(), 40.0);
            let switch: IUIAutomationTogglePattern = name("Wi-Fi").GetCurrentPatternAs(UIA_TogglePatternId).unwrap();
            assert_eq!(switch.CurrentToggleState().unwrap(), ToggleState_On);
            let a: IUIAutomationInvokePattern = name("a").GetCurrentPatternAs(UIA_InvokePatternId).unwrap();
            a.Invoke().unwrap();
            // Windows moves the keyboard there first.
            let next = || loop {
                match acts.recv_timeout(Duration::from_secs(5)).unwrap() {
                    (_, Act::Focus) => {}
                    act => break act,
                }
            };
            assert_eq!(next(), (9, Act::Type("D:\\".into())));
            assert_eq!(next(), (3, Act::Do));
            slider.SetValue(55.0).unwrap();
            assert_eq!(next(), (10, Act::Set(55.0)));
            switch.Toggle().unwrap();
            assert_eq!(next(), (11, Act::Do));
            PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)).unwrap();
        }
        thread.join().unwrap();
    }
}
