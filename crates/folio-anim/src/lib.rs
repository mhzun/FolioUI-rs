//! folio-anim：FolioUI 动画层。
//!
//! 只做一件事：把 `transition` / `animation`（keyframes）算出来的值
//! **原地写回**调用方持有的 `Vec<StyledNode>`，因此布局与绘制阶段不需要任何改动。
//!
//! ```
//! use folio_anim::{Animator, Clock, FrozenClock};
//! use folio_style::{Environment, StyleEngine, Tree};
//!
//! let mut tree = Tree::new();
//! let root = tree.element("div");
//! tree.class(root, "f-card");
//! tree.set_root(root);
//!
//! let engine = StyleEngine::folio();
//! let env = Environment::default();
//! let mut styled = engine.compute(&tree, &env);
//!
//! let clock = FrozenClock::at(3500.0);
//! let mut animator = Animator::new(folio_tokens::keyframes(), folio_tokens::tokens());
//! animator.set_environment(env);
//! animator.sync(&tree, &styled, clock.now_ms());
//! let needs_frame = animator.tick(&mut styled, clock.now_ms());
//! # let _ = needs_frame;
//! ```

pub mod animator;
pub mod clock;
pub mod prop;

pub use animator::{Animator, ScriptedTransition, Slot};
pub use clock::{Clock, FrozenClock, SystemClock};
pub use prop::{expand_property, interpolate, write_value, AnimProp, AnimValue};
