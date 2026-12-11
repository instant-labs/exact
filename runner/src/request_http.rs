/// A [`super::Request`]'s call id ([`crate::Store::call`]). Every `CallId`
/// equals every other, so comparing two requests, to keep one or to replay
/// it, never reads it.
#[derive(Debug, Clone, Copy, Default)]
pub struct CallId(pub Option<u64>);

impl PartialEq for CallId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for CallId {}

/// What a redirect response does: the Fetch standard's `redirect` option.
/// Native transports follow it in Rust, re-checking the grant on every hop;
/// `Manual` hands the 3xx back (its `Location` readable), `Error` fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Redirect {
    /// Follow to the final response.
    #[default]
    Follow,
    /// Return the redirect response itself.
    Manual,
    /// Fail the request on a redirect.
    Error,
}

impl Redirect {
    /// The mode `fetch` names (absent is `follow`), refusing any other word.
    pub fn parse(name: Option<&str>) -> Result<Redirect, String> {
        match name.unwrap_or("follow") {
            "follow" => Ok(Redirect::Follow),
            "manual" => Ok(Redirect::Manual),
            "error" => Ok(Redirect::Error),
            other => Err(format!("redirect: follow, manual or error, not {other}")),
        }
    }

    /// Its name as `fetch` spells it.
    pub fn name(self) -> &'static str {
        match self {
            Redirect::Follow => "follow",
            Redirect::Manual => "manual",
            Redirect::Error => "error",
        }
    }
}

/// Fetch's `RequestCache`, used by the executor or the browser (LLP 1162 D4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheMode {
    /// The author left the mode unsaid; a long poll uses no-store.
    #[default]
    Unspecified,
    /// Use fresh replies and revalidate stale ones.
    Default,
    /// Neither read nor write the cache.
    NoStore,
    /// Ask the network and store the reply.
    Reload,
    /// Revalidate a stored reply before using it.
    NoCache,
    /// Use a stored reply whatever its age, or ask the network.
    ForceCache,
    /// Use a stored reply whatever its age, or fail without asking the network.
    OnlyIfCached,
}

impl CacheMode {
    /// Fetch's spelling; absent is `default`.
    pub fn parse(name: Option<&str>) -> Result<Self, String> {
        match name {
            None => Ok(Self::Unspecified),
            Some("default") => Ok(Self::Default),
            Some("no-store") => Ok(Self::NoStore),
            Some("reload") => Ok(Self::Reload),
            Some("no-cache") => Ok(Self::NoCache),
            Some("force-cache") => Ok(Self::ForceCache),
            Some("only-if-cached") => Ok(Self::OnlyIfCached),
            Some(other) => Err(format!("invalid cache mode: {other}")),
        }
    }

    /// Its name as `fetch` spells it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Unspecified | Self::Default => "default",
            Self::NoStore => "no-store",
            Self::Reload => "reload",
            Self::NoCache => "no-cache",
            Self::ForceCache => "force-cache",
            Self::OnlyIfCached => "only-if-cached",
        }
    }
}

/// Maximum body bytes for a [`super::Request::keepalive`] request (64 KiB, WHATWG Fetch).
pub const MAX_KEEPALIVE_BYTES: usize = 64 << 10;
const _: () = assert!(MAX_KEEPALIVE_BYTES == 65_536);

fn url_scheme(url: &str) -> Option<&str> {
    url.split_once(':').map(|(s, _)| s).filter(|s| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

impl super::Request {
    /// Ask the browser's `fetch` to outlive page teardown (`keepalive: true`;
    /// LLP 1016 D4, LLP 1162). Validated no-op on native hosts.
    pub fn keepalive(mut self) -> Self {
        self.keepalive = true;
        self
    }

    /// Why [`super::Request::keepalive`] is refused: non-HTTP work, a stream,
    /// `body_from`/`body_to`, or a body over [`MAX_KEEPALIVE_BYTES`].
    pub fn keepalive_refusal(&self) -> Option<&'static str> {
        if !self.keepalive {
            return None;
        }
        let non_http = self.storage.is_some()
            || self.continuation.is_some()
            || self.surface.is_some()
            || self.listen.is_some()
            || self.is_native()
            || self.is_auth()
            || self.is_share_ack()
            || self.is_process();
        if non_http {
            Some("keepalive: only HTTP takes keepalive")
        } else if self.stream
            || self.socket
            || self.bytes
            || self.stream_open
            || self.upload_progress
            || self.long_poll.is_some()
        {
            Some("keepalive: a stream cannot use keepalive")
        } else if url_scheme(&self.url)
            .is_some_and(|s| !s.eq_ignore_ascii_case("http") && !s.eq_ignore_ascii_case("https"))
        {
            Some("keepalive: only HTTP takes keepalive")
        } else if self.body_from.is_some() {
            Some("keepalive: cannot be combined with exactBodyFrom")
        } else if self.body_to.is_some() {
            Some("keepalive: cannot be combined with exactBodyTo")
        } else if self.body.len() > MAX_KEEPALIVE_BYTES {
            Some("keepalive: request body exceeds 64 KiB")
        } else {
            None
        }
    }

    /// Why this request's idle timeout is refused, if it is: zero, over
    /// [`super::MAX_TIMEOUT_MS`], or on anything but a WebSocket, event or byte
    /// stream, which an upload, a long poll and a listener are not (LLP
    /// 1016.000 D11). A URL that names no scheme is the web's same-origin
    /// HTTP, as an upload's is. Every host asks it with
    /// [`super::Request::timeout_refusal`].
    pub fn idle_timeout_refusal(&self) -> Option<&'static str> {
        let ms = self.idle_timeout_ms?;
        let taken = self.stream
            && self.listen.is_none()
            && self.long_poll.is_none()
            && !self.upload_progress
            && url_scheme(&self.url).is_none_or(|scheme| {
                ["ws", "wss", "http", "https"]
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known))
            });
        if ms == 0 || ms > super::MAX_TIMEOUT_MS {
            Some("an idle timeout must be 1 to 3600000 ms")
        } else if !taken {
            Some("only a WebSocket, event or byte stream takes an idle timeout")
        } else {
            None
        }
    }

    /// Why this request's deadline is refused, if it is: zero, over
    /// [`super::MAX_TIMEOUT_MS`], on a stream that is neither an HTTP event or
    /// byte stream nor an upload (a WebSocket, a long poll, a listener), or
    /// on work that is not HTTP. A URL that names no scheme is the web's
    /// same-origin HTTP.
    pub fn timeout_refusal(&self) -> Option<&'static str> {
        if let Some(why) = self.idle_timeout_refusal() {
            return Some(why);
        }
        let ms = self.timeout_ms?;
        if ms == 0 || ms > super::MAX_TIMEOUT_MS {
            Some("a request timeout must be 1 to 3600000 ms")
        } else if self.stream
            && !self.upload_progress
            && (self.listen.is_some()
                || self.long_poll.is_some()
                || !url_scheme(&self.url).is_none_or(|scheme| {
                    ["http", "https"]
                        .iter()
                        .any(|known| scheme.eq_ignore_ascii_case(known))
                }))
        {
            Some("only an HTTP event or byte stream, or an upload, takes a timeout")
        } else if self.storage.is_some()
            || self.continuation.is_some()
            || self.surface.is_some()
            || self.is_native()
            || self.is_auth()
            || self.is_share_ack()
        {
            Some("only HTTP takes a timeout")
        } else {
            None
        }
    }

    /// The request a seam that cannot carry this keepalive request sends in
    /// its place, with its index for [`super::Request::refused_stand_in_at`]:
    /// one every host refuses in the same words
    /// ([`super::Request::timeout_refusal`], then
    /// [`super::Request::keepalive_refusal`]) on the same lane, carrying
    /// nothing else but the fetch its outcome answers. So its source's
    /// `parse` sees the refusal a linked source's request gets. `None` when
    /// neither rule refuses it, or when only its body's size does, which
    /// every seam carries.
    pub fn refused_stand_in(&self) -> Option<(u8, Self)> {
        let refusal = |r: &Self| r.timeout_refusal().or(r.keepalive_refusal());
        let why = refusal(self)?;
        let ordered = self.is_ordered();
        let (index, mut stand_in) = (0..)
            .map_while(|index| Some((index, Self::refused_stand_in_at(index, ordered)?)))
            .find(|(_, stand_in)| refusal(stand_in) == Some(why))?;
        stand_in.fetch = self.fetch;
        debug_assert_eq!(stand_in.is_ordered(), ordered);
        Some((index, stand_in))
    }

    /// The stand-in [`super::Request::refused_stand_in`] names by `index`,
    /// on the ordered lane or not; `None` past the last. Each is refused in
    /// the words of one rule a keepalive request can break before its body
    /// is weighed.
    pub fn refused_stand_in_at(index: u8, ordered: bool) -> Option<Self> {
        let http = Self::get("https://refused.invalid/");
        let mut stand_in = match index {
            0 => Self {
                idle_timeout_ms: Some(0),
                ..http
            },
            1 => Self {
                idle_timeout_ms: Some(1),
                ..http
            },
            2 => Self {
                timeout_ms: Some(0),
                ..http
            },
            3 => Self {
                stream: true,
                timeout_ms: Some(1),
                ..http
            },
            4 => Self {
                timeout_ms: Some(1),
                ..Self::get(super::NATIVE_URL)
            },
            5 => Self::get(super::NATIVE_URL),
            6 => Self {
                stream: true,
                ..http
            },
            7 => Self {
                method: "POST".into(),
                ..http
            }
            .body_from("app:/refused"),
            8 => http.body_to("app:/refused"),
            _ => return None,
        }
        .keepalive();
        // An independent one takes a valid ceiling, which no host reads: each refuses it first.
        if !ordered {
            stand_in.http = super::HttpScheduling::Independent {
                max_response_bytes: 1 << 20,
            };
        }
        debug_assert!(stand_in
            .timeout_refusal()
            .or(stand_in.keepalive_refusal())
            .is_some());
        Some(stand_in)
    }

    /// Start a preload alongside the caller's ordinary read on Apple, Linux,
    /// Windows and Android hosts (LLP 1162.000 D5).
    pub fn prefetch(mut self) -> Self {
        self.prefetch = true;
        self
    }

    /// The executor also checks the request's read class at admission.
    pub fn prefetch_refusal(&self) -> Option<&'static str> {
        (self.prefetch && !self.is_plain_http())
            .then_some("exactPrefetch requires a plain HTTP read")
    }

    /// Name a preload; on the web it is accepted and ignored (LLP 1162.000 D1).
    pub fn preload(mut self, name: &str) -> Result<Self, String> {
        self.preload = Some(name.into());
        match self.preload_refusal() {
            Some(why) => Err(why.into()),
            None => Ok(self),
        }
    }

    /// Refuse an invalid name even when a source set the field directly.
    pub fn preload_refusal(&self) -> Option<&'static str> {
        self.preload.as_ref().and_then(|name| {
            let mut bytes = name.bytes();
            (!(bytes.next().is_some_and(|b| b.is_ascii_lowercase())
                && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')))
            .then_some("exactPreload must match ^[a-z][a-z0-9-]*$")
        })
    }

    /// Opt a linked-native non-local continuation out of lane 0's FIFO sequence
    /// onto lane 1 (LLP 1162 D1). The source must implement `DataSource::dispatch`
    /// returning `Dispatch::Run(Work::Later(..))` so author code never blocks an
    /// executor worker, and declares the maximum reply size (`1..=64 MiB`).
    pub fn independent(mut self, max_response_bytes: u32) -> Self {
        self.independent_continuation = Some(max_response_bytes);
        self
    }

    /// Whether it stands as a request of its own: no continuation, or a
    /// GET's body read, which stands as the GET it continues (LLP 1195.000 D5).
    pub fn stands_as_request(&self) -> bool {
        self.continuation.is_none() || self.fetch_body_pull.is_some()
    }

    /// Whether this request is a valid lane-1 independent handoff continuation.
    pub fn is_independent_continuation(&self) -> bool {
        self.independent_continuation.is_some() && self.independent_continuation_refusal().is_none()
    }

    /// Why an `.independent(...)` continuation annotation is refused, if invalid.
    pub fn independent_continuation_refusal(&self) -> Option<&'static str> {
        let max_bytes = self.independent_continuation?;
        if self.continuation.is_none() {
            return Some("Request::independent applies only to Request::continuation; use independent_http for HTTP");
        }
        if self.local {
            return Some("local continuations (HostWork::LOCAL) must remain ordered on lane 0");
        }
        if self.storage.is_some()
            || self.surface.is_some()
            || self.stream
            || self.socket
            || self.listen.is_some()
            || self.http != super::HttpScheduling::Ordered
        {
            return Some("Request::independent cannot be combined with storage, surface, stream, or independent HTTP");
        }
        if !(1..=(64 << 20)).contains(&max_bytes) {
            return Some(
                "Request::independent max_response_bytes must be between 1 byte and 64 MiB",
            );
        }
        None
    }
}

impl super::Request {
    /// Whether the request may change something at its server: an `http:`
    /// or `https:` request whose method is not safe (RFC 9110 §9.2.1), and
    /// no stream, socket, long poll or held request. Once sent, it runs
    /// to its end even if its answer is let go (LLP 1146 D2).
    pub fn has_effects(&self) -> bool {
        self.is_unsafe_http()
            && self.storage.is_none()
            && self.surface.is_none()
            && !self.stream
            && !self.socket
            && self.long_poll.is_none()
            && !self.is_held()
    }

    /// An HTTP request whose method can have effects, including a held request.
    pub fn is_unsafe_http(&self) -> bool {
        self.continuation.is_none()
            && !["GET", "HEAD", "OPTIONS", "TRACE"]
                .iter()
                .any(|method| self.method.eq_ignore_ascii_case(method))
            && exact_grants::origin_of(&self.url)
                .is_ok_and(|origin| matches!(origin.scheme.as_str(), "http" | "https"))
    }
}
