//! What Metron's app shows and how it says it, without drawing anything:
//! the order of the process list, search, totals, histories, the texts of
//! cells and tiles, and the ranges of the Timeline.
//!
//! Everything here is plain computation. It reads no clock, no files and no
//! settings, knows no user-interface library, and can't change a process.
//! Times are Unix milliseconds unless a name says otherwise.

#![deny(unsafe_code)]

pub mod agent;
pub mod busiest;
pub mod clock;
pub mod columns;
pub mod drawn;
pub mod events;
pub mod files;
pub mod filter;
pub mod format;
pub mod happened;
pub mod history;
pub mod inspector;
pub mod linger;
pub mod list;
pub mod moment;
pub mod pace;
pub mod pauses;
pub mod sources;
pub mod text;
pub mod tiles;
pub mod timeline;
pub mod totals;

pub use agent::{AgentStatus, AppLocation};
pub use clock::Clock;
pub use columns::{Column, ColumnWidths, Preset};
pub use events::{EventLog, GraphMarkers, MenuBarActivity};
pub use filter::Filter;
pub use history::{ProcessHistory, ProcessKey, SystemHistory};
pub use linger::RowLinger;
pub use list::{Arrangement, Layout, Query, Scope, arrange};
pub use pace::{SamplingPace, TickSchedule};
pub use sources::SourceReport;
pub use tiles::{Tile, TileKind, TileSummary};
pub use timeline::TimelineRange;
pub use totals::{TotalsColumn, TotalsOrder};
