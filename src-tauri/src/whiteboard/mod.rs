//! Whiteboard (Boards / Pizarras) domain root.
//!
//! Encapsulated application domain within Lazy Worker:
//! - Owns display-local ephemeral Screen sessions, infinite Board window/surface state,
//!   and (in subsequent stages) local transparently encrypted Boards library storage and Narration.
//! - Must stay platform-free (OS concerns live behind `crate::platform::*`) and independent of `crate::meetings`.

pub mod display;
pub mod exit;
pub mod host;
pub mod image_url;
pub mod screen_assets;
pub mod session;
pub mod storage;

pub use display::Rect;
pub use host::Host;
pub use session::{ScreenMode, StrokeOwner, Surface};
