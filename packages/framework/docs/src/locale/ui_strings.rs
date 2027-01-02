//! Texts of the docs chrome, with English and German built in.

/// Localized UI copy rendered by [`crate::DocsShell`] chrome (navbar, sidebar, search modal,
/// table of contents, and footer).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocsUiStrings {
    /// Label inside the navbar search button.
    pub search_button: String,
    /// Input placeholder inside the `⌘K` search modal.
    pub search_placeholder: String,
    /// Prefix shown before the quoted query when no search results match.
    pub search_empty_prefix: String,
    /// Singular result count footer label (`"1 result"`).
    pub result_singular: String,
    /// Plural suffix after the result count (`"results"` -> `"5 results"`).
    pub result_plural: String,
    /// Right-rail and mobile table-of-contents title (`"On this page"`).
    pub on_this_page: String,
    /// Previous-page pagination caption.
    pub previous_page: String,
    /// Next-page pagination caption.
    pub next_page: String,
    /// Footer link label for editing the active page in source control.
    pub edit_this_page: String,
    /// Mobile navigation drawer title.
    pub navigation: String,
    /// Close button accessible label.
    pub close: String,
    /// Accessible label for the human-locale switcher button.
    pub locale_switcher_label: String,
    /// Notice displayed when the requested locale fell back to another locale's page.
    pub fallback_notice: String,
    /// Shown in place of a page that is on its way.
    pub page_loading: String,
    /// Title shown in place of a page that could not be loaded.
    pub page_failed: String,
    /// Title shown in the search modal when its index could not be loaded.
    pub search_failed: String,
    /// What to do when the server did not answer.
    pub load_unreachable: String,
    /// What to do when the server answered with something else.
    pub load_refused: String,
    /// What to do when the site was deployed again since it was opened.
    pub load_outdated: String,
    /// Button that loads the page or the search index again.
    pub try_again: String,
    /// Link that opens the site anew.
    pub reload_page: String,
}

impl Default for DocsUiStrings {
    fn default() -> Self {
        Self::english()
    }
}

impl DocsUiStrings {
    /// Built-in English (`en`) documentation chrome copy.
    #[must_use]
    pub fn english() -> Self {
        Self {
            search_button: "Search".to_owned(),
            search_placeholder: "Search pages, headings, and APIs…".to_owned(),
            search_empty_prefix: "No results for".to_owned(),
            result_singular: "1 result".to_owned(),
            result_plural: "results".to_owned(),
            on_this_page: "On this page".to_owned(),
            previous_page: "Previous".to_owned(),
            next_page: "Next".to_owned(),
            edit_this_page: "Edit this page on GitHub".to_owned(),
            navigation: "Navigation".to_owned(),
            close: "Close".to_owned(),
            locale_switcher_label: "Documentation language".to_owned(),
            fallback_notice: "This page is not yet translated into the selected language; showing the default language.".to_owned(),
            page_loading: "Loading documentation page…".to_owned(),
            page_failed: "This page could not be loaded".to_owned(),
            search_failed: "Search could not be loaded".to_owned(),
            load_unreachable: "Check your connection and try again.".to_owned(),
            load_refused: "The server did not answer as expected. Try again in a moment.".to_owned(),
            load_outdated: "The documentation has changed since you opened it. Reload the page to continue.".to_owned(),
            try_again: "Try again".to_owned(),
            reload_page: "Reload page".to_owned(),
        }
    }

    /// Built-in German (`de`) documentation chrome copy.
    #[must_use]
    pub fn german() -> Self {
        Self {
            search_button: "Suchen".to_owned(),
            search_placeholder: "Seiten, Überschriften und APIs durchsuchen…".to_owned(),
            search_empty_prefix: "Keine Ergebnisse für".to_owned(),
            result_singular: "1 Ergebnis".to_owned(),
            result_plural: "Ergebnisse".to_owned(),
            on_this_page: "Auf dieser Seite".to_owned(),
            previous_page: "Zurück".to_owned(),
            next_page: "Weiter".to_owned(),
            edit_this_page: "Diese Seite auf GitHub bearbeiten".to_owned(),
            navigation: "Navigation".to_owned(),
            close: "Schließen".to_owned(),
            locale_switcher_label: "Dokumentationssprache".to_owned(),
            fallback_notice: "Diese Seite ist noch nicht übersetzt; es wird die Standardsprache angezeigt.".to_owned(),
            page_loading: "Seite wird geladen…".to_owned(),
            page_failed: "Diese Seite konnte nicht geladen werden".to_owned(),
            search_failed: "Die Suche konnte nicht geladen werden".to_owned(),
            load_unreachable: "Prüfe deine Internetverbindung und versuche es erneut.".to_owned(),
            load_refused: "Der Server hat nicht wie erwartet geantwortet. Versuche es gleich noch einmal.".to_owned(),
            load_outdated: "Die Dokumentation hat sich geändert, seit du sie geöffnet hast. Lade die Seite neu.".to_owned(),
            try_again: "Erneut versuchen".to_owned(),
            reload_page: "Seite neu laden".to_owned(),
        }
    }

    /// Formats the result count footer (`"1 result"` / `"4 results"`).
    #[must_use]
    pub fn format_result_count(&self, count: usize) -> String {
        if count == 1 {
            self.result_singular.clone()
        } else {
            format!("{count} {}", self.result_plural)
        }
    }
}
