//! The addresses of the workspace. The path says what is shown, the query what is open and
//! selected there.

use std::fmt;
use std::str::FromStr;

use nativeview_router::define_routes;

// #region routes
define_routes! {
    /// Outer pages.
    pub enum AppRoute {
        #[route("/", title = "Home")]
        Home,
        /// The frame of one project. Another `id` builds it anew, another `page` does not.
        #[route("/projects/:id/*page", title = "Project")]
        Project {
            id: u32,
            #[nest]
            page: ProjectPage,
        },
        #[route("/*path", title = "Not found")]
        NotFound { path: Option<String> },
    }
}

define_routes! {
    /// Pages inside of a project.
    pub enum ProjectPage {
        #[route("/", title = "Overview")]
        Overview,
        #[route("/documents", title = "Documents")]
        Documents {
            /// The document open in the right pane.
            #[query("doc")]
            document: Option<String>,
            /// What the right pane shows of it.
            #[query(default)]
            tab: Tab,
        },
        #[route("/*path", title = "Not found")]
        NotFound { path: Option<String> },
    }
}
// #endregion routes

/// Tab of the right pane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Details,
    Notes,
}

impl fmt::Display for Tab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Details => "details",
            Self::Notes => "notes",
        })
    }
}

impl FromStr for Tab {
    type Err = ();

    fn from_str(raw: &str) -> Result<Self, ()> {
        match raw {
            "details" => Ok(Self::Details),
            "notes" => Ok(Self::Notes),
            _ => Err(()),
        }
    }
}
