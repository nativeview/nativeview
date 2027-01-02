//! How the page of a route reaches the browser: what a route asks for and what a server does.

/// Where the HTML of a route is made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RenderMode {
    /// Once, ahead of the requests; every request gets the same bytes.
    Ssg,
    /// For each request, sending suspense boundaries as they settle.
    #[default]
    Ssr,
    /// In the browser alone: the page is an empty place to mount the app.
    Spa,
}

/// When the browser starts the app on a page that came with its HTML.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HydrationMode {
    /// As soon as the boot module is there.
    #[default]
    Load,
    /// After the browser has painted the page.
    Paint,
    /// At the first pointer, touch, key, focus or click. Early taps on links are kept and replayed
    /// once the router is there.
    Intent,
}
