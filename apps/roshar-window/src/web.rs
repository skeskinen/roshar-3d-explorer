//! What the program needs from the browser, instead of `native.rs`.
//!
//! A page has no threads without special headers from its server. So web workers run the same program
//! once more, each with a world of its own, and get their work as messages: see `roshar_render::remote`.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use roshar_pack::WorldPack;
use roshar_render::{
    Renderer, WorldMaps,
    remote::{self, Ticket, Workshop},
};
use roshar_sound::{Levels, RATE, Shot, Sort, VARIANTS, Voice, shot, voice};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioContextState, BiquadFilterNode,
    BiquadFilterType, GainNode, HtmlCanvasElement, MessageEvent, StereoPannerNode, Worker,
    WorkerOptions, WorkerType,
};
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

/// A keyboard on the screen shows only for a field that can be typed in. This one cannot be seen.
#[derive(Default)]
pub struct Keyboard {
    field: Option<Field>,
}

struct Field {
    input: web_sys::HtmlInputElement,
    typed: Rc<RefCell<Option<String>>>,
    entered: Rc<Cell<bool>>,
    _types: Closure<dyn FnMut()>,
    _enters: Closure<dyn FnMut(web_sys::KeyboardEvent)>,
}

impl Field {
    fn open() -> Option<Self> {
        // Letters under 16 pixels make iPhones zoom in.
        const STYLE: &str = "position:fixed;top:0;left:0;width:1px;height:1px;opacity:0;border:0;padding:0;\
                             font-size:16px";
        let document = window().document()?;
        let made = document.create_element("input").ok()?;
        for (name, value) in [
            ("style", STYLE),
            ("autocomplete", "off"),
            ("autocapitalize", "none"),
            ("spellcheck", "false"),
            ("enterkeyhint", "search"),
            ("aria-label", "Search"),
        ] {
            made.set_attribute(name, value).ok()?;
        }
        document.body()?.append_child(&made).ok()?;
        let input: web_sys::HtmlInputElement = made.dyn_into().ok()?;
        let (typed, entered) = (Rc::new(RefCell::new(None)), Rc::new(Cell::new(false)));
        let (field, to) = (input.clone(), typed.clone());
        let types = Closure::<dyn FnMut()>::new(move || *to.borrow_mut() = Some(field.value()));
        let to = entered.clone();
        let enters = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
            move |event: web_sys::KeyboardEvent| to.set(to.get() || event.key() == "Enter"),
        );
        input.set_oninput(Some(types.as_ref().unchecked_ref()));
        input.set_onkeydown(Some(enters.as_ref().unchecked_ref()));
        Some(Self {
            input,
            typed,
            entered,
            _types: types,
            _enters: enters,
        })
    }
}

impl Keyboard {
    /// Show it if something is typed, with what is there already; otherwise put it away. Browsers allow that only
    /// while they tell of a finger that was lifted.
    pub fn show(&mut self, typing: Option<&str>) {
        if let Some(text) = typing {
            if self.field.is_none() {
                self.field = Field::open();
            }
            if let Some(field) = &self.field {
                field.input.set_value(text);
                let _ = field.input.focus();
            }
        } else if let Some(field) = &self.field {
            let _ = field.input.blur();
        }
    }

    /// All that is in the field, if that has changed.
    pub fn typed(&self) -> Option<String> {
        self.field.as_ref()?.typed.take()
    }

    pub fn entered(&self) -> bool {
        self.field.as_ref().is_some_and(|f| f.entered.take())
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

/// Stands for a voice instead of a form of a shot.
const VOICE: u8 = 255;

/// Jobs of two bytes ask for a sound: which one, and in which form. The answer has the samples of the left side and then
/// those of the right.
fn make_sound(job: &[u8]) -> Option<Vec<u8>> {
    let &[which, form] = job else {
        return None;
    };
    let samples = if form == VOICE {
        voice(*Voice::ALL.get(which as usize)?).concat()
    } else {
        shot(*Sort::ALL.get(which as usize)?, form as u32)
    };
    Some(samples.iter().flat_map(|x| x.to_le_bytes()).collect())
}

struct Playing {
    gain: GainNode,
    pan: StereoPannerNode,
    filter: BiquadFilterNode,
}

/// The sounds that are ready, and what they go through.
struct Desk {
    context: AudioContext,
    master: GainNode,
    voices: RefCell<Vec<Option<Playing>>>,
    shots: RefCell<Vec<Option<AudioBuffer>>>,
    /// A voice came that has not been told how loud to be.
    more: Cell<bool>,
    _hides: Closure<dyn FnMut()>,
}

impl Desk {
    fn open() -> Result<Rc<Self>, JsValue> {
        /// Beyond this, samples are no longer told apart.
        const MOST: f32 = 3.0;
        let context = AudioContext::new()?;
        let (master, shaper) = (context.create_gain()?, context.create_wave_shaper()?);
        master.gain().set_value(0.0);
        // As the mixer does it elsewhere: never over 1, however much comes together.
        let mut curve: Vec<f32> = (0..=1024)
            .map(|i| ((i as f32 / 512.0 - 1.0) * MOST).tanh())
            .collect();
        shaper.set_curve_opt_f32_slice(Some(&mut curve));
        let before = context.create_gain()?;
        before.gain().set_value(1.0 / MOST);
        (master.connect_with_audio_node(&before)?)
            .connect_with_audio_node(&shaper)?
            .connect_with_audio_node(&context.destination())?;
        // A page that nobody sees gets no more pictures, and would go on with its last sound.
        let shown = context.clone();
        let hides = Closure::<dyn FnMut()>::new(move || {
            let hidden = window().document().is_some_and(|d| d.hidden());
            let _ = if hidden {
                shown.suspend()
            } else {
                shown.resume()
            };
        });
        if let Some(document) = window().document() {
            document.add_event_listener_with_callback(
                "visibilitychange",
                hides.as_ref().unchecked_ref(),
            )?;
        }
        Ok(Rc::new(Self {
            context,
            master,
            voices: RefCell::new(Voice::ALL.map(|_| None).into()),
            shots: RefCell::new(vec![None; Sort::COUNT * VARIANTS as usize]),
            more: Cell::new(false),
            _hides: hides,
        }))
    }

    fn buffer(&self, bytes: &[u8], sides: usize) -> Result<AudioBuffer, JsValue> {
        let mut samples: Vec<f32> = (bytes.chunks_exact(4))
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        let long = samples.len() / sides;
        let buffer = (self.context).create_buffer(sides as u32, long as u32, RATE as f32)?;
        for (side, part) in samples.chunks_mut(long.max(1)).enumerate() {
            buffer.copy_to_channel(part, side as i32)?;
        }
        Ok(buffer)
    }

    /// From a buffer through a filter and to its side.
    fn wire(&self, buffer: &AudioBuffer) -> Result<(AudioBufferSourceNode, Playing), JsValue> {
        let source = self.context.create_buffer_source()?;
        source.set_buffer(Some(buffer));
        let one = Playing {
            gain: self.context.create_gain()?,
            pan: self.context.create_stereo_panner()?,
            filter: self.context.create_biquad_filter()?,
        };
        one.filter.set_type(BiquadFilterType::Lowpass);
        one.filter.q().set_value(0.0);
        (source.connect_with_audio_node(&one.filter)?)
            .connect_with_audio_node(&one.pan)?
            .connect_with_audio_node(&one.gain)?
            .connect_with_audio_node(&self.master)?;
        Ok((source, one))
    }

    /// Take in a sound that was made.
    fn store(&self, job: [u8; 2], bytes: &[u8]) -> Result<(), JsValue> {
        let which = job[0] as usize;
        if job[1] == VOICE {
            let (source, one) = self.wire(&self.buffer(bytes, 2)?)?;
            one.gain.gain().set_value(0.0);
            source.set_loop(true);
            source.start()?;
            self.voices.borrow_mut()[which] = Some(one);
            self.more.set(true);
        } else {
            let at = which * VARIANTS as usize + job[1] as usize;
            self.shots.borrow_mut()[at] = Some(self.buffer(bytes, 1)?);
        }
        Ok(())
    }

    fn set(&self, levels: &Levels, share: f32) -> Result<(), JsValue> {
        const EASE: f64 = 0.12;
        let now = self.context.current_time();
        self.master.gain().set_target_at_time(share, now, EASE)?;
        for (one, level) in self.voices.borrow().iter().zip(&levels.0) {
            if let Some(one) = one {
                (one.gain.gain()).set_target_at_time(level.gain, now, EASE)?;
                (one.pan.pan()).set_target_at_time(level.pan, now, EASE)?;
                (one.filter.frequency()).set_target_at_time(level.cutoff, now, EASE)?;
            }
        }
        Ok(())
    }

    fn start(&self, s: &Shot) -> Result<(), JsValue> {
        let at = s.sort as usize * VARIANTS as usize + (s.form % VARIANTS) as usize;
        if let Some(buffer) = &self.shots.borrow()[at] {
            let (source, one) = self.wire(buffer)?;
            source.playback_rate().set_value(s.speed);
            // The panner gives each side of a single one 0.7.
            one.gain
                .gain()
                .set_value(s.level.gain * std::f32::consts::SQRT_2);
            one.pan.pan().set_value(s.level.pan);
            one.filter.frequency().set_value(s.level.cutoff);
            source.start()?;
        }
        Ok(())
    }
}

/// Sound through the browser. It starts with the first click or key, before which browsers allow none.
pub struct Speaker {
    crew: Crew,
    desk: Option<Rc<Desk>>,
    failed: bool,
    last: Option<(Levels, f32)>,
}

impl Speaker {
    pub fn new(crew: &Crew) -> Self {
        Self {
            crew: crew.clone(),
            desk: None,
            failed: false,
            last: None,
        }
    }

    /// The user did something: from now on the browser allows sound.
    pub fn wake(&mut self) {
        if let Some(desk) = &self.desk {
            if desk.context.state() == AudioContextState::Suspended {
                let _ = desk.context.resume();
            }
            return;
        }
        if self.failed || self.last.is_none_or(|l| l.1 == 0.0) {
            return;
        }
        let desk = match Desk::open() {
            Ok(desk) => desk,
            Err(err) => {
                web_sys::console::warn_2(&"There is no sound:".into(), &err);
                self.failed = true;
                return;
            }
        };
        self.desk = Some(desk.clone());
        self.last = None;
        let hands = self.crew.hands.clone();
        spawn_local(async move {
            let voices = (0..Voice::COUNT as u8).map(|v| [v, VOICE]);
            let shots =
                (0..Sort::COUNT as u8).flat_map(|s| (0..VARIANTS as u8).map(move |f| [s, f]));
            for job in voices.chain(shots) {
                // The last of them has the least to do for the landscape.
                let bytes = match hands.last() {
                    Some(hand) => hand.ask(&job).await,
                    None => make_sound(&job).unwrap_or_default(),
                };
                if let Err(err) = desk.store(job, &bytes) {
                    web_sys::console::warn_1(&err);
                }
            }
        });
    }

    /// What is to be heard from now on. `share` is the volume.
    pub fn play(&mut self, levels: &Levels, shots: Vec<Shot>, share: f32) {
        let now = Some((*levels, share));
        let Some(desk) = &self.desk else {
            self.last = now;
            return;
        };
        if self.last != now || desk.more.take() {
            self.last = now;
            let _ = desk.set(levels, share);
        }
        for s in &shots {
            let _ = desk.start(s);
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
        let job = job.to_vec();
        let answer = make_sound(&job).unwrap_or_else(|| shop.answer(&job));
        Uint8Array::from(&answer[..])
    });
    let _ = Reflect::set(&global, &"answer".into(), &answer.into_js_value());
}
