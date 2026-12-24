//! What the program needs from the browser, instead of `native.rs`.
//!
//! A page has no threads without special headers from its server. So web workers run the same program
//! once more, each with a world of its own, and get their work as messages: see `roshar_render::remote`.

use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

use anyhow::{Context, Result, anyhow};
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use roshar_pack::WorldPack;
use roshar_render::{
    Renderer, WorldMaps,
    remote::{self, Ticket, Workshop},
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{HtmlCanvasElement, MessageEvent, Worker, WorkerOptions, WorkerType};
use winit::{
    platform::web::WindowAttributesExtWebSys,
    window::{Window, WindowAttributes},
};

const SETTINGS: &str = "roshar-3d-explorer";

fn window() -> web_sys::Window {
    web_sys::window().expect("a page")
}

fn element(id: &str) -> Option<web_sys::Element> {
    window().document()?.get_element_by_id(id)
}

/// The canvas of the page, which gives the size.
pub fn attributes(_: (u32, u32)) -> WindowAttributes {
    let canvas = element("roshar").and_then(|e| e.dyn_into::<HtmlCanvasElement>().ok());
    WindowAttributes::default().with_canvas(canvas)
}

/// The page this runs in, for links to it.
pub fn page() -> Option<String> {
    let location = window().location();
    let href = location.href().ok()?;
    Some(href.split('#').next().unwrap_or_default().to_string())
}

/// What comes after `#` in the address, as arguments of the program: `eye=1,2,3&yaw=4` is
/// `--eye=1,2,3 --yaw=4`.
pub fn arguments() -> Vec<String> {
    let hash = window().location().hash().unwrap_or_default();
    let parts = hash.trim_start_matches('#').split('&');
    let given = parts.filter(|p| !p.is_empty()).map(|p| format!("--{p}"));
    std::iter::once("roshar-window".to_string())
        .chain(given)
        .collect()
}

/// Read a file that lies beside the page.
pub async fn fetch(path: &str) -> Result<Vec<u8>> {
    let read = async {
        let response = JsFuture::from(window().fetch_with_str(path)).await?;
        let response: web_sys::Response = response.dyn_into()?;
        if !response.ok() {
            return Err(JsValue::from(format!("status {}", response.status())));
        }
        let buffer = JsFuture::from(response.array_buffer()?).await?;
        Ok(Uint8Array::new(&buffer).to_vec())
    };
    (read.await)
        .map_err(|e: JsValue| anyhow!("{}", e.as_string().unwrap_or_else(|| format!("{e:?}"))))
        .with_context(|| format!("{path} can't be read"))
}

/// Keys go to the canvas from the start.
pub fn show(_: &Window) {
    if let Some(canvas) = element("roshar").and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        let _ = canvas.focus();
    }
}

/// The first picture is there: take the notice away.
pub fn ready() {
    if let Some(notice) = element("notice") {
        notice.remove();
    }
}

pub fn log(text: &str) {
    web_sys::console::log_1(&text.into());
}

pub fn fail(text: &str) {
    web_sys::console::error_1(&text.into());
    if let Some(notice) = element("notice") {
        notice.set_text_content(Some(text));
    }
}

pub fn run(work: impl Future<Output = ()> + 'static) {
    spawn_local(work);
}

pub fn open_url(url: &str) {
    let _ = window().open_with_url_and_target(url, "_blank");
}

#[derive(Default)]
pub struct Clipboard {}

impl Clipboard {
    pub fn set(&mut self, text: &str) {
        let copied = window().navigator().clipboard().write_text(text);
        let text = text.to_string();
        spawn_local(async move {
            if JsFuture::from(copied).await.is_err() {
                log(&text);
            }
        });
    }
}

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok()?
}

pub fn load_settings() -> Option<String> {
    storage()?.get_item(SETTINGS).ok()?
}

pub fn save_settings(text: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(SETTINGS, text);
    }
}

/// Jobs that one worker has at a time, so that it need not wait for the next one.
const AT_HAND: usize = 2;
/// Time per picture for building landscape if there are no workers.
const WORK: Duration = Duration::from_millis(12);

struct Hand {
    worker: Worker,
    /// What waits for answers, in the order of the questions.
    waiting: Rc<RefCell<VecDeque<Function>>>,
    _listens: Closure<dyn FnMut(MessageEvent)>,
}

impl Hand {
    fn hire(world: &Uint8Array) -> Result<Self, JsValue> {
        let options = WorkerOptions::new();
        options.set_type(WorkerType::Module);
        let worker = Worker::new_with_options("./worker.js", &options)?;
        let waiting = Rc::new(RefCell::new(VecDeque::<Function>::new()));
        let asked = waiting.clone();
        let listens = Closure::new(move |event: MessageEvent| {
            let first = asked.borrow_mut().pop_front();
            if let Some(resolve) = first {
                let _ = resolve.call1(&JsValue::NULL, &event.data());
            }
        });
        worker.set_onmessage(Some(listens.as_ref().unchecked_ref()));
        let start = Object::new();
        Reflect::set(&start, &"module".into(), &wasm_bindgen::module())?;
        Reflect::set(&start, &"world".into(), world)?;
        worker.post_message(&start)?;
        Ok(Self {
            worker,
            waiting,
            _listens: listens,
        })
    }

    fn free(&self) -> usize {
        AT_HAND.saturating_sub(self.waiting.borrow().len())
    }

    async fn ask(&self, job: &[u8]) -> Vec<u8> {
        let answer = Promise::new(&mut |resolve, _| {
            self.waiting.borrow_mut().push_back(resolve);
        });
        if let Err(err) = self.worker.post_message(&Uint8Array::from(job)) {
            web_sys::console::error_1(&err);
        }
        match JsFuture::from(answer).await {
            Ok(bytes) => Uint8Array::new(&bytes).to_vec(),
            Err(_) => Vec::new(),
        }
    }
}

type Answers = Vec<(Ticket, Vec<u8>)>;

/// The workers, if the browser gives us any.
#[derive(Clone)]
pub struct Crew {
    hands: Rc<Vec<Hand>>,
    answers: Rc<RefCell<Answers>>,
}

impl Crew {
    pub fn hire(world: &[u8]) -> Self {
        let cores = window().navigator().hardware_concurrency() as usize;
        let world = Uint8Array::from(world);
        let hands: Result<Vec<_>, _> = (0..(cores / 2).clamp(1, 4))
            .map(|_| Hand::hire(&world))
            .collect();
        Self {
            hands: Rc::new(hands.unwrap_or_else(|err| {
                web_sys::console::warn_1(&err);
                Vec::new()
            })),
            answers: Rc::default(),
        }
    }

    /// The maps of the world, made by everybody together.
    pub async fn maps(&self, world: &WorldPack) -> Option<WorldMaps> {
        if self.hands.is_empty() {
            return None;
        }
        let jobs = remote::map_jobs(world, self.hands.len());
        let asked: Vec<_> = (jobs.into_iter().enumerate())
            .map(|(i, job)| {
                let crew = self.clone();
                wasm_bindgen_futures::future_to_promise(async move {
                    let answer = crew.hands[i % crew.hands.len()].ask(&job).await;
                    Ok(Uint8Array::from(&answer[..]).into())
                })
            })
            .collect();
        let mut answers = Vec::new();
        for one in asked {
            answers.push(Uint8Array::new(&JsFuture::from(one).await.ok()?).to_vec());
        }
        remote::join_maps(&answers)
    }

    /// Hand out what is missing, and take in what is finished.
    pub fn serve(&mut self, renderer: &mut Renderer) {
        if self.hands.is_empty() {
            return renderer.work(WORK);
        }
        for (ticket, answer) in self.answers.borrow_mut().drain(..) {
            renderer.finish_job(ticket, &answer);
        }
        for i in 0..self.hands.len() {
            for _ in 0..self.hands[i].free() {
                let Some((ticket, job)) = renderer.take_job() else {
                    return;
                };
                let (hands, answers) = (self.hands.clone(), self.answers.clone());
                spawn_local(async move {
                    let answer = hands[i].ask(&job).await;
                    answers.borrow_mut().push((ticket, answer));
                });
            }
        }
    }
}

/// Whether this is a worker of the page, and not the page itself.
pub fn is_worker() -> bool {
    web_sys::window().is_none()
}

/// Set up what `worker.js` calls for every job.
pub fn work() {
    let global = js_sys::global();
    let world = Reflect::get(&global, &"world".into()).expect("the world");
    let world = crate::read_world(&Uint8Array::new(&world).to_vec()).expect("the same world");
    let mut shop = Workshop::new(world);
    let answer = Closure::<dyn FnMut(Uint8Array) -> Uint8Array>::new(move |job: Uint8Array| {
        Uint8Array::from(&shop.answer(&job.to_vec())[..])
    });
    let _ = Reflect::set(&global, &"answer".into(), &answer.into_js_value());
}
