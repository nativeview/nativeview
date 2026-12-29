//! Full-text search and faceted filters over data an app already holds: no server, no I/O, no dependencies.
//!
//! - [`Index`] finds documents by words in weighted fields. It ignores case and accents (`Koenig` finds
//!   `König`), completes the last word while somebody types, looks inside compound words, and tolerates typing
//!   errors in words it does not know.
//! - [`Matcher`] says which parts of any text a query matched, for highlighting, and [`excerpt`] cuts the
//!   passage around them out of a long text.
//! - [`Facets`] narrows a set of documents by several groups of values and counts what each further value would
//!   leave.
//!
//! ## Quick Start
//!
//! ```rust
//! use nativeview_search::{Facets, Index, Selection};
//!
//! let books = [("Emma", "Jane Austen", 1815), ("Émile Zola: Germinal", "Mining and a strike", 1885)];
//! let mut index = Index::builder(&[4.0, 1.0]);
//! for (title, about, _) in books {
//!     index.add(&[title, about]);
//! }
//! let index = index.build();
//!
//! let results = index.search("emile");
//! assert_eq!(results.hits[0].document, 1);
//! assert_eq!(results.matcher.ranges("Émile Zola"), [0..6]);
//!
//! // One group: before or after 1850.
//! let facets = Facets::builder(books.len()).group(2, |book| [usize::from(books[book].2 >= 1850)]).build();
//! let counts = facets.count(&results.documents(), &Selection::default());
//! assert_eq!(counts.of(0), [0, 1]);
//! ```

mod distance;
mod excerpt;
mod facets;
mod index;
mod intent;
mod set;
mod words;

pub use excerpt::{Excerpt, excerpt};
pub use facets::{Counts, Facets, FacetsBuilder, Selection};
pub use index::{Hit, Index, IndexBuilder, Matcher, Results};
pub use intent::{
    DEFAULT_STOP_WORDS, IntentEntry, IntentMap, IntentMapBuilder, IntentMatch, IntentMatchKind,
    IntentScoring, IntentScratch,
};
pub use set::DocumentSet;
pub use words::{Word, fold, words};
