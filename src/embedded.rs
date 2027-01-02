//! The embedded HTML is the only document allowed to call the desktop API.
use std::cell::OnceCell;
use wry::http::Uri;

#[derive(Default)]
pub struct Document {
    initial_load: OnceCell<bool>,
}

impl Document {
    pub fn allow_initial_load(&self, url: &str) -> bool {
        // NavigateToString can report a data URI at NavigationStarting. Consume
        // the first attempt even on failure. No later page may replace the UI.
        let embedded = url == "about:blank" || url.starts_with("data:text/html;");
        self.initial_load.set(embedded).is_ok() && embedded
    }

    pub fn allow_ipc(&self, source: &Uri) -> bool {
        // WebView2 reports about:blank as the document location in both cases.
        // Wry gets this URI from WebMessageReceived, outside the JSON payload.
        self.initial_load.get() == Some(&true) && source == "about:blank"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_embedded_load_can_navigate() {
        for start in ["about:blank", "data:text/html;charset=utf-8,home"] {
            let document = Document::default();
            assert!(document.allow_initial_load(start));
            for url in [
                start,
                "about:blank",
                "data:text/html;base64,IA==",
                "file:///example.html",
                "https://example.invalid/",
            ] {
                assert!(!document.allow_initial_load(url));
            }
            assert!(document.allow_ipc(&Uri::from_static("about:blank")));
        }
    }

    #[test]
    fn unexpected_initial_navigation_keeps_the_bridge_closed() {
        for url in [
            "https://example.invalid/",
            "http://127.0.0.1/",
            "file:///example.html",
            "about:blank#other",
            "data:text/plain,example",
        ] {
            let document = Document::default();
            assert!(!document.allow_initial_load(url));
            assert!(!document.allow_initial_load("about:blank"));
            assert!(!document.allow_ipc(&Uri::from_static("about:blank")));
        }
    }

    #[test]
    fn ipc_requires_the_embedded_document_and_its_exact_source() {
        let document = Document::default();
        let source = Uri::from_static("about:blank");
        assert!(!document.allow_ipc(&source));
        assert!(document.allow_initial_load("about:blank"));
        for uri in [
            "https://example.invalid/",
            "http://127.0.0.1/",
            "about:other",
            "/",
        ] {
            assert!(!document.allow_ipc(&Uri::from_static(uri)));
        }
        assert!(document.allow_ipc(&source));
    }
}
