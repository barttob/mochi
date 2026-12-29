//! Mochi drawing kit: element trees (`Node`), pure layout into draw lists, and the geometry surfaces use.
//!
//! Bits and surfaces describe what to show as a `Node`; `layout` turns it into `DrawOp`s and hit regions in DIPs;
//! `mochi-windows` paints the ops with Direct2D, on screen or into an image.

pub mod aloud;
pub mod controls;
pub mod draw;
pub mod edit;
pub mod glyph;
pub mod grid;
pub mod layout;
pub mod mark;
pub mod node;
pub mod preview;

pub use draw::{DrawOp, Font, Hit, HitTarget, Laid, Measure, RectF};
pub use layout::{layout, layout_upright};
pub use mark::Mark;
pub use node::{Align, ItemState, ListItem, Node, Text, Tone};
