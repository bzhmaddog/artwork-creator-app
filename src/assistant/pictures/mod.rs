//! The services that make pictures: their models, the sizes they offer and what they cost.

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use ureq::http::Response;
use ureq::typestate::{WithBody, WithoutBody};
use ureq::{Body, RequestBuilder, SendBody};

use super::Failure;
use super::connector::{self, CONNECT, POLL, hide_key};
use super::keys::{Key, Store};
use super::settings::agent;
use crate::document::{P2, is_low_dpi};
use crate::i18n::tr;

mod google;
mod openai;
pub mod settings;
mod source;

/// When [`Offer::dollars`] were read from the services' price lists.
pub const PRICES_OF: &str = "2026-12-31";
/// The most an answer may hold, in bytes: an 8K picture as PNG, in base64.
const ANSWER_LIMIT: u64 = 400 << 20;
/// For what a service says of a model.
const CHECK_TOTAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Google,
    OpenAi,
}

#[derive(Debug)]
pub struct Model {
    pub id: &'static str,
    /// It can make transparent backgrounds.
    pub transparent: bool,
    sizes: Sizes,
}

/// The sizes a model makes.
#[derive(Debug)]
enum Sizes {
    /// The pixels of each of [`GOOGLE_SIZES`] it has, smallest first, by aspect ratio.
    Google(&'static [Ratio]),
    /// See [`openai::sizes`].
    OpenAi,
}

/// An aspect ratio's name and its pixels at each size.
type Ratio = (&'static str, &'static [[u32; 2]]);

/// What a request is told of the size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Google {
        ratio: &'static str,
        size: &'static str,
    },
    /// Width and height.
    Pixels([u32; 2]),
}

/// A size a picture can be asked in, for one place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offer {
    pub size: Size,
    pub px: [u32; 2],
    /// What it prints at in that place.
    pub dpi: f32,
    /// None where the service publishes no price.
    pub dollars: Option<f64>,
}

/// A picture to make.
pub struct Request {
    /// A [`Model::id`] of the service.
    pub model: &'static str,
    pub prompt: String,
    pub size: Size,
    /// Only for a model that can.
    pub transparent: bool,
    /// The picture to change, if it isn't a new one.
    pub source: Option<Source>,
}

/// A picture to send: a file's content and its type.
pub struct Source {
    pub data: Vec<u8>,
    pub mime: &'static str,
}

/// Google's names for its sizes and what a picture of each costs, smallest first.
const GOOGLE_SIZES: [(&str, f64); 4] = [
    ("1K", 0.0336),
    ("2K", 0.0504),
    ("4K", 0.113),
    ("8K", 0.3402),
];

/// Google's image generation guide, "Aspect ratios and image size".
const NANO_BANANA_3: &[Ratio] = &[
    (
        "1:1",
        &[[1024, 1024], [2048, 2048], [4096, 4096], [8192, 8192]],
    ),
    (
        "1:4",
        &[[512, 2048], [1024, 4096], [2048, 8192], [4096, 16384]],
    ),
    (
        "1:8",
        &[[352, 2816], [704, 5632], [1408, 11264], [2816, 22528]],
    ),
    (
        "2:3",
        &[[832, 1248], [1664, 2496], [3328, 4992], [6656, 9984]],
    ),
    (
        "3:2",
        &[[1248, 832], [2496, 1664], [4992, 3328], [9984, 6656]],
    ),
    (
        "3:4",
        &[[864, 1152], [1752, 2336], [3504, 4672], [7008, 9344]],
    ),
    (
        "4:1",
        &[[2048, 512], [4096, 1024], [8192, 2048], [16384, 4096]],
    ),
    (
        "4:3",
        &[[1152, 864], [2336, 1752], [4672, 3504], [9344, 7008]],
    ),
    (
        "4:5",
        &[[895, 1120], [1817, 2272], [3634, 4544], [7268, 9088]],
    ),
    (
        "5:4",
        &[[1120, 895], [2272, 1817], [4544, 3634], [9088, 7268]],
    ),
    (
        "8:1",
        &[[2816, 352], [5632, 704], [11264, 1408], [22528, 2816]],
    ),
    (
        "9:16",
        &[[756, 1344], [1530, 2720], [3060, 5440], [6120, 10880]],
    ),
    (
        "16:9",
        &[[1344, 756], [2720, 1530], [5440, 3060], [10880, 6120]],
    ),
    (
        "21:9",
        &[[1493, 640], [3061, 1312], [6122, 2624], [12244, 5248]],
    ),
];

/// As [`NANO_BANANA_3`], without 8K.
const NANO_BANANA_2_1: &[Ratio] = &[
    ("1:1", &[[1024, 1024], [2048, 2048], [4096, 4096]]),
    ("1:4", &[[512, 2048], [1024, 4096], [2048, 8192]]),
    ("1:8", &[[384, 3072], [768, 6144], [1536, 12288]]),
    ("2:3", &[[848, 1264], [1696, 2528], [3392, 5056]]),
    ("3:2", &[[1264, 848], [2528, 1696], [5056, 3392]]),
    ("3:4", &[[896, 1200], [1792, 2400], [3584, 4800]]),
    ("4:1", &[[2048, 512], [4096, 1024], [8192, 2048]]),
    ("4:3", &[[1200, 896], [2400, 1792], [4800, 3584]]),
    ("4:5", &[[928, 1152], [1856, 2304], [3712, 4608]]),
    ("5:4", &[[1152, 928], [2304, 1856], [4608, 3712]]),
    ("8:1", &[[3072, 384], [6144, 768], [12288, 1536]]),
    ("9:16", &[[768, 1376], [1536, 2752], [3072, 5504]]),
    ("16:9", &[[1376, 768], [2752, 1536], [5504, 3072]]),
    ("21:9", &[[1584, 672], [3168, 1344], [6336, 2688]]),
];

/// The first is the default.
const GOOGLE_MODELS: [Model; 2] = [
    Model {
        id: "gemini-nano-banana-3",
        transparent: true,
        sizes: Sizes::Google(NANO_BANANA_3),
    },
    Model {
        id: "gemini-nano-banana-2.1",
        transparent: false,
        sizes: Sizes::Google(NANO_BANANA_2_1),
    },
];

/// The first is the default.
const OPENAI_MODELS: [Model; 2] = [
    Model {
        id: "gpt-image-2.6-sunburst",
        transparent: true,
        sizes: Sizes::OpenAi,
    },
    Model {
        id: "gpt-image-2.6-flare",
        transparent: true,
        sizes: Sizes::OpenAi,
    },
];

impl Service {
    pub const ALL: [Service; 2] = [Service::Google, Service::OpenAi];

    /// The name it is saved under: never change one.
    pub fn id(self) -> &'static str {
        match self {
            Service::Google => "google",
            Service::OpenAi => "openai",
        }
    }

    pub fn from_id(id: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|s| s.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Service::Google => "Google",
            Service::OpenAi => "OpenAI",
        }
    }

    /// The name its key is kept under, shared with the provider of the same company.
    pub fn key_id(self) -> &'static str {
        match self {
            Service::Google => "gemini",
            Service::OpenAi => "openai",
        }
    }

    /// It bills the picture sent to be changed apart, for more than next to nothing.
    pub fn bills_source(self) -> bool {
        match self {
            Service::Google => false,
            Service::OpenAi => true,
        }
    }

    /// Its documentation says that its pictures have an invisible watermark.
    pub fn watermarks(self) -> bool {
        match self {
            Service::Google => true,
            Service::OpenAi => false,
        }
    }

    pub fn models(self) -> &'static [Model] {
        match self {
            Service::Google => &GOOGLE_MODELS,
            Service::OpenAi => &OPENAI_MODELS,
        }
    }

    /// Its model of this id, or else its usual one.
    pub fn model(self, id: &str) -> &'static Model {
        let models = self.models();
        models.iter().find(|m| m.id == id).unwrap_or(&models[0])
    }
}

/// The key of `service`. It may wait for the user: not to be called on the UI thread.
pub fn read_key(service: Service, keys: Option<&Store>) -> Result<Key, Failure> {
    let keys = keys.ok_or(Failure::Key)?;
    let key = keys.get(service.key_id()).map_err(Failure::Other)?;
    key.ok_or(Failure::Key)
}

/// Asks `service` for a picture, once, and waits for it: its file, as received, which may not be
/// what was asked for. It costs money, and a `stop` doesn't take that back. Not to be called on
/// the UI thread.
pub fn make(
    service: Service,
    request: &Request,
    key: &Key,
    stop: Option<&AtomicBool>,
) -> Result<Vec<u8>, Failure> {
    match service {
        Service::Google => google::make(google::ADDRESS, request, key, stop),
        Service::OpenAi => openai::make(openai::ADDRESS, request, key, stop),
    }
}

/// Whether `service` takes the key and has the model, without making a picture: it is free. It
/// waits for the answer, until `stop` is set: not to be called on the UI thread.
pub fn check(service: Service, model: &str, key: &Key, stop: &AtomicBool) -> Result<(), Failure> {
    match service {
        Service::Google => google::check(google::ADDRESS, model, key, stop),
        Service::OpenAi => openai::check(openai::ADDRESS, model, key, stop),
    }
}

/// What a request to a service needs.
struct Api {
    agent: ureq::Agent,
    address: String,
    key: Key,
    limit: u64,
}

impl Api {
    fn new(address: &str, key: &Key, total: Duration) -> Api {
        Api {
            agent: agent(address, CONNECT, total),
            address: address.to_owned(),
            key: key.clone(),
            limit: ANSWER_LIMIT,
        }
    }

    fn post(&self, path: &str) -> RequestBuilder<WithBody> {
        prepared(self.agent.post(format!("{}/{path}", self.address)))
    }

    fn get(&self, path: &str) -> RequestBuilder<WithoutBody> {
        prepared(self.agent.get(format!("{}/{path}", self.address)))
    }

    /// The body of a successful answer, or why there is none: `failure` tells the kind of an
    /// error from its status and body.
    fn body_of(
        &self,
        response: Result<Response<Body>, ureq::Error>,
        failure: impl FnOnce(u16, &str) -> Failure,
    ) -> Result<Body, Failure> {
        let response = response.map_err(|e| self.unreachable(&e))?;
        connector::body_of(response).map_err(|(status, text)| failure(status, &text))
    }

    /// Asks for a picture with `request` and its `body`: a successful answer, read whole, or why
    /// there is none, as [`Api::body_of`]. Once the body has started to leave, a failure that
    /// doesn't tell that nothing was made is [`Failure::MaybeBilled`].
    fn ask(
        &self,
        request: RequestBuilder<WithBody>,
        body: &[u8],
        failure: impl FnOnce(u16, &str) -> Failure,
    ) -> Result<Value, Failure> {
        let mut sent = Sent {
            rest: body,
            begun: false,
        };
        let response = request
            .header("content-length", body.len())
            .send(SendBody::from_reader(&mut sent));
        if let Err(e) = &response
            && sent.begun
        {
            return Err(self.maybe_billed(e));
        }
        let mut body = self.body_of(response, |status, text| {
            broken_down(status, text, failure(status, text))
        })?;
        let mut json = Vec::new();
        let mut reader = body.as_reader().take(self.limit);
        let read = reader.read_to_end(&mut json);
        if reader.limit() == 0 {
            let too_large = tr!("ASSISTANT_ANSWER_TOO_LARGE").to_string();
            return Err(Failure::MaybeBilled(too_large));
        }
        match (serde_json::from_slice(&json), read) {
            // Whole, even if the connection failed after it: the picture is paid for.
            (Ok(answer), _) => Ok(answer),
            (Err(_), Err(e)) => Err(self.maybe_billed(&e)),
            (Err(_), Ok(_)) => Err(Failure::MaybeBilled(
                tr!("ASSISTANT_ANSWER_CUT").to_string(),
            )),
        }
    }

    fn maybe_billed(&self, error: &dyn std::error::Error) -> Failure {
        Failure::MaybeBilled(hide_key(&error.to_string(), Some(&self.key)))
    }

    fn unreachable(&self, error: &dyn std::error::Error) -> Failure {
        Failure::Network(hide_key(&error.to_string(), Some(&self.key)))
    }
}

/// A request's body, which tells whether any of it was taken to be sent. ureq takes it once it is
/// connected and has sent the headers; until then, the service has nothing to make.
struct Sent<'a> {
    rest: &'a [u8],
    begun: bool,
}

impl Read for Sent<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.begun = true;
        self.rest.read(buffer)
    }
}

/// The kind of an error in a picture service's words, as [`connector::server_failure`]. There, an
/// error about images is one that would come again; here, all are about images, so only one of the
/// request itself is.
fn server_failure(status: Option<u16>, message: &str, key: &Key) -> Failure {
    may_pass(
        status,
        connector::server_failure(status, message, Some(key)),
    )
}

/// `failure`, without saying that it would come again when it is the service's own.
fn may_pass(status: Option<u16>, failure: Failure) -> Failure {
    match failure {
        Failure::Rejected(why) if !matches!(status, Some(400..=499)) => Failure::Other(why),
        failure => failure,
    }
}

/// `failure`, which a request for a picture was answered with, as one that may be billed when the
/// service, or what stands before it, broke down on the way. Not when it says that it refused, nor
/// when it was too busy to start (429, 503).
fn broken_down(status: u16, body: &str, failure: Failure) -> Failure {
    let body = body.to_lowercase();
    let refused = [
        "safety system",
        "content policy",
        "was rejected",
        "was blocked",
    ];
    match failure {
        Failure::Other(why)
            if matches!(status, 500 | 502 | 504) && !refused.iter().any(|r| body.contains(r)) =>
        {
            Failure::MaybeBilled(why)
        }
        failure => failure,
    }
}

/// With what every request has.
fn prepared<B>(request: RequestBuilder<B>) -> RequestBuilder<B> {
    request
        .config()
        // An error's body says what is wrong.
        .http_status_as_error(false)
        .build()
}

/// A picture in base64, or None when there is none or it is damaged.
fn decoded(data: &Value) -> Option<Vec<u8>> {
    let data = STANDARD.decode(data.as_str()?).ok()?;
    (!data.is_empty()).then_some(data)
}

/// Runs `request`, which uses `agent`, until `stop` is set if there is one.
fn until_stopped<T: Send + 'static>(
    agent: &ureq::Agent,
    stop: Option<&AtomicBool>,
    request: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let Some(stop) = stop else {
        return request();
    };
    if stop.load(Ordering::Relaxed) {
        return Err(Failure::Stopped);
    }
    // On a thread of its own, so that a stop is seen while it waits.
    let (sender, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(request());
    });
    loop {
        match answer.recv_timeout(POLL) {
            Ok(answer) => return answer,
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => {
                // Ends what the thread waits for.
                agent.clone().shutdown();
                return Err(Failure::Stopped);
            }
            Err(RecvTimeoutError::Timeout) => {}
            // The thread panicked.
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Failure::Other(tr!("ASSISTANT_ANSWER_CUT").to_string()));
            }
        }
    }
}

/// The sizes `model` offers for a place of `mm` that the picture is to `cover`, or else
/// to fit in, smallest first. Each has the ratio closest to the place's, which crops the
/// least when covering and leaves the least room when fitting.
pub fn offers(model: &Model, mm: P2, cover: bool) -> Vec<Offer> {
    offers_for(model, mm[0] / mm[1], |px| {
        // Millimeters for each pixel, as `Layer::fit_to` scales it.
        let (x, y) = (mm[0] / px[0] as f32, mm[1] / px[1] as f32);
        25.4 / if cover { x.max(y) } else { x.min(y) }
    })
}

/// The same for the ratio closest to `wanted`, width over height, where a picture of so many
/// pixels prints at `dpi`.
pub fn offers_for(model: &Model, wanted: f32, dpi: impl Fn([u32; 2]) -> f32) -> Vec<Offer> {
    let ratios = match model.sizes {
        Sizes::Google(ratios) => ratios,
        Sizes::OpenAi => {
            let offer = |px| Offer {
                size: Size::Pixels(px),
                px,
                dpi: dpi(px),
                dollars: openai::dollars(px),
            };
            return openai::sizes(wanted).map(offer).to_vec();
        }
    };
    // The part of the picture or of the place, whichever is wasted, that is used.
    let used = |px: [u32; 2]| {
        let shape = px[0] as f32 / px[1] as f32;
        shape.min(wanted) / shape.max(wanted)
    };
    GOOGLE_SIZES
        .iter()
        .enumerate()
        .filter_map(|(i, &(size, dollars))| {
            let (ratio, px) = ratios
                .iter()
                .filter_map(|&(ratio, px)| Some((ratio, *px.get(i)?)))
                .max_by(|a, b| used(a.1).total_cmp(&used(b.1)))?;
            Some(Offer {
                size: Size::Google { ratio, size },
                px,
                dpi: dpi(px),
                dollars: Some(dollars),
            })
        })
        .collect()
}

/// The smallest offer that prints well, or else the largest. `offers` as [`offers`] gives
/// them.
pub fn best(offers: &[Offer]) -> usize {
    offers
        .iter()
        .position(|o| !is_low_dpi(o.dpi))
        .unwrap_or(offers.len().saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::assistant::settings::Provider;
    use crate::assistant::testing::{Answer, NOWHERE, key, server};
    use crate::document::{Layer, MIN_PRINT_DPI};

    fn model(id: &str) -> &'static Model {
        Service::Google
            .models()
            .iter()
            .find(|m| m.id == id)
            .unwrap()
    }

    fn banana_3() -> &'static Model {
        model("gemini-nano-banana-3")
    }

    #[test]
    fn services_are_found_by_their_id() {
        for service in Service::ALL {
            assert_eq!(Service::from_id(service.id()), Some(service));
        }
        assert_eq!(Service::Google.id(), "google");
        assert_eq!(Service::Google.key_id(), "gemini");
        assert_eq!(Service::OpenAi.id(), "openai");
        assert_eq!(Service::OpenAi.key_id(), Provider::OpenAi.id());
        assert_eq!(Service::from_id("nobody"), None);
    }

    #[test]
    fn a_service_reads_the_key_of_its_company() {
        let dir = std::env::temp_dir().join(format!("artwork-pictures-key-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let keys = Store::file(dir.join("keys.json"));
        let read = |keys| read_key(Service::Google, keys).map(|key| key.expose().to_owned());
        assert_eq!(read(None), Err(Failure::Key));
        assert_eq!(read(Some(&keys)), Err(Failure::Key));
        keys.set(Provider::Gemini.id(), "a-key").unwrap();
        let got = read(Some(&keys));
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(got.as_deref(), Ok("a-key"));
    }

    #[test]
    fn a_panel_gets_the_smallest_size_that_prints_well() {
        let offers = offers(banana_3(), [400.0, 250.0], true);
        let offer = &offers[best(&offers)];
        assert_eq!(
            offer.size,
            Size::Google {
                ratio: "3:2",
                size: "2K"
            }
        );
        assert_eq!(offer.px, [2496, 1664]);
        assert_eq!(offer.dpi.floor(), 158.0);
        assert_eq!(offer.dollars, Some(0.0504));
    }

    #[test]
    fn the_largest_is_picked_when_none_prints_well() {
        let offers = offers(model("gemini-nano-banana-2.1"), [1200.0, 800.0], true);
        let offer = &offers[best(&offers)];
        assert!(matches!(offer.size, Size::Google { size: "4K", .. }));
        assert!(offer.dpi < MIN_PRINT_DPI);
    }

    #[test]
    fn a_long_strip_gets_a_long_ratio() {
        let offers = offers(banana_3(), [400.0, 50.0], true);
        assert_eq!(offers.len(), 4);
        for offer in offers {
            assert!(matches!(offer.size, Size::Google { ratio: "8:1", .. }));
        }
    }

    #[test]
    fn banana_2_1_offers_no_8k() {
        let model = model("gemini-nano-banana-2.1");
        let sizes: Vec<_> = offers(model, [400.0, 250.0], true)
            .iter()
            .map(|o| match o.size {
                Size::Google { size, .. } => size,
                Size::Pixels(_) => panic!("{o:?}"),
            })
            .collect();
        assert_eq!(sizes, ["1K", "2K", "4K"]);
    }

    #[test]
    fn the_default_model_and_which_make_transparent_backgrounds() {
        let models = |service: Service| {
            assert_eq!(service.model("").id, service.models()[0].id);
            (service.models().iter())
                .map(|m| (m.id, m.transparent))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            models(Service::Google),
            [
                ("gemini-nano-banana-3", true),
                ("gemini-nano-banana-2.1", false)
            ]
        );
        assert_eq!(
            models(Service::OpenAi),
            [
                ("gpt-image-2.6-sunburst", true),
                ("gpt-image-2.6-flare", true)
            ]
        );
    }

    #[test]
    fn a_picture_fitted_in_its_place_prints_finer() {
        // 2496 x 1664 in 400 x 250 mm: its height fills the place.
        let offers = offers(banana_3(), [400.0, 250.0], false);
        assert_eq!(offers[1].px, [2496, 1664]);
        assert_eq!(offers[1].dpi.floor(), 169.0);
    }

    #[test]
    fn dpi_is_what_the_layer_will_have() {
        for model in Service::ALL.into_iter().flat_map(Service::models) {
            // The last is longer than OpenAI's pictures can be.
            for mm in [[400.0, 250.0], [250.0, 400.0], [90.0, 90.0], [500.0, 50.0]] {
                for cover in [true, false] {
                    for offer in offers(model, mm, cover) {
                        let mut layer = Layer::new(1, String::new(), PathBuf::new());
                        layer.size_px = offer.px;
                        layer.fit_to([0.0, 0.0], mm, cover);
                        let dpi = layer.print_dpi().unwrap();
                        assert!((dpi - offer.dpi).abs() < 0.1, "{dpi} {}", offer.dpi);
                    }
                }
            }
        }
    }

    /// Why a request of each service to `address`, given anew each time, fails.
    fn failures(address: impl Fn() -> String) -> [Failure; 2] {
        let request = |service: Service| Request {
            model: service.models()[0].id,
            prompt: "Neon city".into(),
            size: offers(&service.models()[0], [400.0, 250.0], true)[0].size,
            transparent: false,
            source: None,
        };
        [
            google::make(&address(), &request(Service::Google), &key("a-key"), None).unwrap_err(),
            openai::make(&address(), &request(Service::OpenAi), &key("a-key"), None).unwrap_err(),
        ]
    }

    #[test]
    fn nothing_was_sent_to_a_service_that_isnt_reached() {
        // The second doesn't talk TLS: the request never leaves either.
        let not_secure = || server(vec![Answer::closed()]).0.replace("http:", "https:");
        for failure in failures(|| NOWHERE.into())
            .into_iter()
            .chain(failures(not_secure))
        {
            assert!(matches!(failure, Failure::Network(_)), "{failure:?}");
        }
    }

    #[test]
    fn a_connection_lost_after_the_request_may_have_been_billed() {
        for answer in [Answer::closed, || Answer::new(200, "{\"a\": [").short()] {
            for failure in failures(|| server(vec![answer()]).0) {
                assert!(matches!(failure, Failure::MaybeBilled(_)), "{failure:?}");
            }
        }
    }

    #[test]
    fn a_service_that_broke_down_may_have_billed() {
        let error = |code: &str, message: &str| {
            serde_json::json!({"error": {"code": code, "message": message}}).to_string()
        };
        let billed = |status: u16, body: String| {
            let answer = || server(vec![Answer::new(status, body.as_str())]).0;
            failures(answer).map(|f| matches!(f, Failure::MaybeBilled(_)))
        };
        for status in [500, 502, 504] {
            for body in [error("internal", "The image failed."), "<html>".into()] {
                assert_eq!(billed(status, body.clone()), [true; 2], "{status} {body}");
            }
        }
        // Nothing was done.
        for status in [400, 429, 503] {
            assert_eq!(
                billed(status, error("busy", "Later.")),
                [false; 2],
                "{status}"
            );
        }
        let refused = "Your request was rejected by the safety system.";
        assert_eq!(billed(500, error("internal", refused)), [false; 2]);
    }

    /// It is free, whatever the answer.
    #[test]
    fn a_check_is_never_billed() {
        let going = AtomicBool::new(false);
        let broken = || server(vec![Answer::new(500, "Oops")]).0;
        for failure in [
            google::check(&broken(), "a-model", &key("a-key"), &going),
            openai::check(&broken(), "a-model", &key("a-key"), &going),
        ] {
            assert!(matches!(failure, Err(Failure::Other(_))), "{failure:?}");
        }
    }

    #[test]
    fn a_wait_too_long_may_have_been_billed() {
        for answer in [Answer::silent(), Answer::new(200, "{\"a\": [").held()] {
            let (address, requests) = server(vec![answer]);
            let api = Api::new(&address, &key("a-key"), Duration::from_millis(500));
            let failure = api.ask(api.post("a"), b"{\"b\": 1}", |_, _| Failure::Stopped);
            let failure = failure.unwrap_err();
            assert!(matches!(failure, Failure::MaybeBilled(_)), "{failure:?}");
            let sent = requests.recv().unwrap();
            assert_eq!(sent["body"], serde_json::json!({"b": 1}));
            assert_eq!(sent["headers"]["content-length"], "8");
        }
    }

    fn at_openai(mm: P2) -> Vec<Offer> {
        offers(&Service::OpenAi.models()[0], mm, true)
    }

    #[test]
    fn sizes_are_ones_openai_takes() {
        for w in (10..=1200).step_by(35) {
            for h in (10..=1200).step_by(35) {
                let offers = at_openai([w as f32, h as f32]);
                assert_eq!(offers.len(), 3);
                assert!(offers.is_sorted_by(|a, b| a.px[0] * a.px[1] < b.px[0] * b.px[1]));
                for offer in offers {
                    let [x, y] = offer.px;
                    let asked = format!("{w} x {h} mm: {x} x {y}");
                    assert_eq!(offer.size, Size::Pixels([x, y]));
                    assert!(x % 16 == 0 && y % 16 == 0, "{asked}");
                    assert!(x <= 3840 && y <= 3840, "{asked}");
                    assert!(x <= 3 * y && y <= 3 * x, "{asked}");
                    assert!((655_360..=8_294_400).contains(&(x * y)), "{asked}");
                    // The place's ratio, or the nearest allowed.
                    let wanted = (w as f32 / h as f32).clamp(1.0 / 3.0, 3.0);
                    let off = x as f32 / y as f32 / wanted;
                    assert!((0.98..=1.02).contains(&off), "{asked}: {off}");
                }
            }
        }
    }

    #[test]
    fn openais_sizes_are_as_large_as_they_can_be() {
        let px = |mm| at_openai(mm).iter().map(|o| o.px).collect::<Vec<_>>();
        assert_eq!(px([600.0, 400.0])[0], [1536, 1024]);
        assert_eq!(px([160.0, 90.0])[1..], [[2560, 1440], [3840, 2160]]);
        // Its longest side stops this one before its pixels do.
        assert_eq!(px([500.0, 50.0])[2], [3840, 1280]);
        assert_eq!(px([50.0, 500.0])[2], [1280, 3840]);
    }

    #[test]
    fn a_panel_at_openai() {
        let offers = at_openai([400.0, 250.0]);
        assert_eq!(best(&offers), 1);
        assert!(offers[1].dpi >= MIN_PRINT_DPI, "{}", offers[1].dpi);
    }

    #[test]
    fn openais_prices_are_those_it_publishes() {
        assert_eq!(openai::dollars([1024, 1024]), Some(0.053));
        assert_eq!(at_openai([600.0, 400.0])[0].dollars, Some(0.041));
        assert_eq!(at_openai([400.0, 600.0])[0].dollars, Some(0.041));
        for offer in at_openai([400.0, 250.0]) {
            assert_eq!(offer.dollars, None);
        }
    }
}
