//! Cola global de procesos en segundo plano (decision del propietario, v1.0.0).
//!
//! Se pueden lanzar varias acciones seguidas aunque ya haya una en marcha: corren hasta
//! [`MAX_RUNNING`] a la vez y el resto espera su turno en orden de llegada. Dos acciones que
//! comparten un recurso (winget, la Boveda, el Registro, el plan de energia...) van por el mismo
//! carril y nunca coinciden; las de disco pesado corren de a [`MAX_DISK_HEAVY`] (regla
//! `MAX_STORAGE_TASKS = 2` de la v0.5.x).
//!
//! Cada vista conserva sus mensajes con [`ViewTasks`]: una tarea termina cuando su emisor se
//! cierra, asi que un fallo inesperado o una tarea quitada de la cola nunca deja la vista ocupada.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use winopti_core::task_control::TaskControl;

/// Procesos que corren a la vez como maximo.
pub const MAX_RUNNING: usize = 3;
/// Procesos de disco pesado (escaneos de Almacenamiento) que corren a la vez como maximo.
pub const MAX_DISK_HEAVY: usize = 2;
/// Tareas falladas que se recuerdan hasta que la ventana las avisa.
const MAX_PENDING_FAILURES: usize = 20;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Como se agenda una tarea.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskSpec {
    /// Vista que la lanzo (para el panel de tareas).
    pub view: &'static str,
    pub label: String,
    /// Carril exclusivo: dos tareas del mismo carril nunca corren a la vez.
    pub lane: Option<&'static str>,
    /// Cuenta para el limite de tareas de disco pesadas.
    pub disk_heavy: bool,
}

/// Fila del panel de tareas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskInfo {
    pub id: u64,
    pub view: &'static str,
    pub label: String,
    pub running: bool,
    /// Segundos en marcha (o esperando, si esta en cola).
    pub secs: u64,
    /// La tarea en marcha admite cancelacion.
    pub cancellable: bool,
    /// Porcentaje real que informo la tarea en marcha (`None`: sin dato; se ve una barra animada).
    pub pct: Option<u8>,
    /// El porcentaje real lleva [`STALL_AFTER`] sin moverse (una etapa larga, como indexar miles
    /// de archivos): la barra conserva su relleno y un tramo recorre lo que falta, para que no
    /// parezca congelada.
    pub stalled: bool,
    /// Ultima etapa que informo ("Inspeccionando Documentos...").
    pub detail: String,
}

/// Tiempo sin que cambie el porcentaje real para que la barra muestre que la tarea sigue viva.
pub const STALL_AFTER: Duration = Duration::from_secs(2);

/// `true` si hay porcentaje real y no se ha movido en [`STALL_AFTER`].
pub fn progress_stalled(pct: Option<u8>, unchanged_for: Duration) -> bool {
    pct.is_some() && unchanged_for >= STALL_AFTER
}

/// Avance que informa una tarea: el porcentaje solo si es real (nunca uno calculado por el
/// tiempo que lleva) y la etapa en palabras.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    pub pct: Option<u8>,
    pub detail: String,
}

/// Mensajes de una vista que pueden traer el avance de su tarea, para el Centro de avisos y la
/// barra superior. Por defecto un mensaje no trae avance.
pub trait TaskMessage {
    fn progress(&self) -> Option<Progress> {
        None
    }
}

struct Queued {
    id: u64,
    spec: TaskSpec,
    job: Job,
    since: Instant,
    ctrl: Option<TaskControl>,
}

struct Running {
    id: u64,
    spec: TaskSpec,
    since: Instant,
    ctrl: Option<TaskControl>,
    progress: Progress,
    /// Desde cuando el porcentaje real no cambia.
    pct_since: Instant,
}

#[derive(Default)]
struct HubState {
    next_id: u64,
    running: Vec<Running>,
    queue: VecDeque<Queued>,
    /// Nombres de las tareas que se detuvieron por un fallo, aun sin avisar.
    failed: Vec<String>,
}

/// Indice de la primera tarea en cola que puede arrancar ya, respetando el orden de llegada,
/// el limite global, los carriles exclusivos y el limite de disco.
pub fn pick_next(running: &[&TaskSpec], queued: &[&TaskSpec]) -> Option<usize> {
    if running.len() >= MAX_RUNNING {
        return None;
    }
    let heavy = running.iter().filter(|s| s.disk_heavy).count();
    queued.iter().position(|q| {
        let lane_free = q
            .lane
            .is_none_or(|lane| !running.iter().any(|r| r.lane == Some(lane)));
        lane_free && (!q.disk_heavy || heavy < MAX_DISK_HEAVY)
    })
}

/// Agenda global de tareas.
pub struct TaskHub {
    state: Mutex<HubState>,
}

static HUB: OnceLock<TaskHub> = OnceLock::new();

/// La agenda unica de la app.
pub fn hub() -> &'static TaskHub {
    HUB.get_or_init(TaskHub::new)
}

impl TaskHub {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(HubState::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HubState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Pone una tarea en la cola y arranca lo que quepa. Devuelve su identificador.
    pub fn submit(&'static self, spec: TaskSpec, ctrl: Option<TaskControl>, job: Job) -> u64 {
        let (id, to_start) = {
            let mut st = self.lock();
            st.next_id += 1;
            let id = st.next_id;
            st.queue.push_back(Queued {
                id,
                spec,
                job,
                since: Instant::now(),
                ctrl,
            });
            (id, Self::pump(&mut st))
        };
        self.launch(to_start);
        id
    }

    /// Mueve de la cola a "en marcha" todo lo que pueda arrancar.
    fn pump(st: &mut HubState) -> Vec<(u64, Job)> {
        let mut out = Vec::new();
        loop {
            let idx = {
                let running: Vec<&TaskSpec> = st.running.iter().map(|r| &r.spec).collect();
                let queued: Vec<&TaskSpec> = st.queue.iter().map(|q| &q.spec).collect();
                pick_next(&running, &queued)
            };
            let Some(q) = idx.and_then(|i| st.queue.remove(i)) else {
                break;
            };
            st.running.push(Running {
                id: q.id,
                spec: q.spec,
                since: Instant::now(),
                ctrl: q.ctrl,
                progress: Progress::default(),
                pct_since: Instant::now(),
            });
            out.push((q.id, q.job));
        }
        out
    }

    fn launch(&'static self, jobs: Vec<(u64, Job)>) {
        for (id, job) in jobs {
            let spawned = std::thread::Builder::new()
                .name(format!("winoptiai-tarea-{id}"))
                .spawn(move || {
                    // Un fallo dentro de la tarea no debe dejar su lugar ocupado para siempre.
                    // Queda anotado en crash.log (crash_guard) y la campana lo avisa.
                    if catch_unwind(AssertUnwindSafe(job)).is_err() {
                        self.record_failure(id);
                    }
                    self.finish(id);
                });
            if spawned.is_err() {
                // Sin hilo, la tarea se descarta (su emisor se cierra y la vista lo nota).
                self.finish(id);
            }
        }
    }

    fn record_failure(&self, id: u64) {
        let mut st = self.lock();
        let label = st
            .running
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.spec.label.clone());
        if let Some(label) = label {
            if st.failed.len() < MAX_PENDING_FAILURES {
                st.failed.push(label);
            }
        }
    }

    /// Tareas que se detuvieron por un fallo desde la ultima consulta (para avisar en la campana).
    pub fn take_failures(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().failed)
    }

    fn finish(&'static self, id: u64) {
        let to_start = {
            let mut st = self.lock();
            st.running.retain(|r| r.id != id);
            Self::pump(&mut st)
        };
        self.launch(to_start);
    }

    /// Quita una tarea de la cola, o pide cancelar una en marcha si lo admite.
    pub fn cancel(&self, id: u64) -> bool {
        let removed = {
            let mut st = self.lock();
            if let Some(pos) = st.queue.iter().position(|q| q.id == id) {
                st.queue.remove(pos)
            } else {
                if let Some(ctrl) = st
                    .running
                    .iter()
                    .find(|r| r.id == id)
                    .and_then(|r| r.ctrl.as_ref())
                {
                    ctrl.cancel();
                    return true;
                }
                return false;
            }
        };
        // Se suelta fuera del candado: al descartar la tarea se cierra su emisor.
        drop(removed);
        true
    }

    /// Vacia la cola y pide cancelar lo que este en marcha (cierre de la app).
    pub fn cancel_all(&self) {
        let dropped: Vec<Queued> = {
            let mut st = self.lock();
            for r in &st.running {
                if let Some(ref c) = r.ctrl {
                    c.cancel();
                }
            }
            st.queue.drain(..).collect()
        };
        drop(dropped);
    }

    /// `true` si la tarea esta corriendo ahora mismo.
    pub fn is_running(&self, id: u64) -> bool {
        self.lock().running.iter().any(|r| r.id == id)
    }

    /// Puesto en la cola (1 = la siguiente), o `None` si ya arranco o termino.
    pub fn queue_position(&self, id: u64) -> Option<usize> {
        self.lock()
            .queue
            .iter()
            .position(|q| q.id == id)
            .map(|p| p + 1)
    }

    /// Guarda el ultimo avance de una tarea en marcha (si ya termino, no hace nada).
    pub fn set_progress(&self, id: u64, progress: Progress) {
        if let Some(r) = self.lock().running.iter_mut().find(|r| r.id == id) {
            let pct = progress.pct.map(|p| p.min(100));
            // Solo un porcentaje distinto reinicia la cuenta: una etapa nueva con el mismo
            // porcentaje sigue contando como "sin moverse".
            if pct != r.progress.pct {
                r.pct_since = Instant::now();
            }
            r.progress = Progress {
                pct,
                detail: progress.detail,
            };
        }
    }

    /// `true` si la tarea esta en marcha con un porcentaje real que no cambia hace un rato.
    pub fn is_stalled(&self, id: u64) -> bool {
        self.lock()
            .running
            .iter()
            .find(|r| r.id == id)
            .is_some_and(|r| progress_stalled(r.progress.pct, r.pct_since.elapsed()))
    }

    /// Tareas en marcha (primero) y en cola (en orden).
    pub fn snapshot(&self) -> Vec<TaskInfo> {
        let st = self.lock();
        let running = st.running.iter().map(|r| TaskInfo {
            id: r.id,
            view: r.spec.view,
            label: r.spec.label.clone(),
            running: true,
            secs: r.since.elapsed().as_secs(),
            cancellable: r.ctrl.is_some(),
            pct: r.progress.pct,
            stalled: progress_stalled(r.progress.pct, r.pct_since.elapsed()),
            detail: r.progress.detail.clone(),
        });
        let queued = st.queue.iter().map(|q| TaskInfo {
            id: q.id,
            view: q.spec.view,
            label: q.spec.label.clone(),
            running: false,
            secs: q.since.elapsed().as_secs(),
            cancellable: true,
            pct: None,
            stalled: false,
            detail: String::new(),
        });
        running.chain(queued).collect()
    }

    /// (en marcha, en cola).
    pub fn counts(&self) -> (usize, usize) {
        let st = self.lock();
        (st.running.len(), st.queue.len())
    }
}

/// Cierre de la app: vacia la cola, pide cancelar lo que corre y espera hasta `max` a que cada
/// tarea llegue a su punto seguro (p. ej. la Boveda confirma su registro). Devuelve cuantas
/// seguian en marcha al vencer la espera. Nunca mata procesos externos (winget, instaladores).
pub fn shutdown(max: Duration) -> usize {
    let h = hub();
    h.cancel_all();
    let start = Instant::now();
    while h.counts().0 > 0 && start.elapsed() < max {
        thread::sleep(Duration::from_millis(50));
    }
    h.counts().0
}

/// Duracion corta para la lista de tareas ("45 s", "3 min 05 s").
pub fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min {:02} s", secs / 60, secs % 60)
    } else {
        format!("{} h {:02} min", secs / 3600, (secs % 3600) / 60)
    }
}

/// Texto corto para la barra superior: la primera tarea (con su porcentaje real, si lo hay) y
/// cuantas mas hay.
pub fn summary_label(tasks: &[TaskInfo]) -> Option<String> {
    let first = tasks.iter().find(|t| t.running).or_else(|| tasks.first())?;
    let running = tasks.iter().filter(|t| t.running).count();
    let queued = tasks.len() - running;
    let mut label = first.label.clone();
    if let Some(p) = first.pct {
        // "Limpiando temporales · 45 %" (sin los puntos suspensivos de la etiqueta).
        label = format!("{} · {p} %", label.trim_end_matches("...").trim_end());
    }
    if running > 1 {
        label.push_str(&format!(" (+{} en marcha)", running - 1));
    }
    if queued > 0 {
        label.push_str(&format!(" | {queued} en cola"));
    }
    Some(label)
}

struct ViewTask<M> {
    id: u64,
    key: String,
    label: String,
    rx: Receiver<M>,
}

/// Tareas de una vista: cada una entrega sus mensajes por su propio canal.
/// Estado de una tarea de la vista, para listarla con su avance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewTaskState {
    pub key: String,
    pub label: String,
    pub running: bool,
    /// Posicion en la cola (1 = la siguiente), si aun espera.
    pub queue_pos: Option<usize>,
    /// En marcha con un porcentaje real que no se mueve hace un rato (ver [`TaskInfo::stalled`]).
    pub stalled: bool,
}

pub struct ViewTasks<M> {
    view: &'static str,
    hub: &'static TaskHub,
    tasks: Vec<ViewTask<M>>,
}

impl<M: TaskMessage + Send + 'static> ViewTasks<M> {
    pub fn new(view: &'static str) -> Self {
        Self::with_hub(view, hub())
    }

    /// Con una agenda propia (pruebas).
    pub fn with_hub(view: &'static str, hub: &'static TaskHub) -> Self {
        Self {
            view,
            hub,
            tasks: Vec::new(),
        }
    }

    /// Encola una tarea identificada por `key`; si ya hay una con esa clave (en marcha o en
    /// cola) no se repite y devuelve `false`.
    pub fn spawn<F>(
        &mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        lane: Option<&'static str>,
        disk_heavy: bool,
        f: F,
    ) -> bool
    where
        F: FnOnce(Sender<M>) + Send + 'static,
    {
        self.spawn_inner(
            key.into(),
            label.into(),
            lane,
            disk_heavy,
            None,
            move |_, tx| f(tx),
        )
    }

    /// Igual que [`ViewTasks::spawn`], con un [`TaskControl`] para cancelar en marcha.
    pub fn spawn_ctrl<F>(
        &mut self,
        key: impl Into<String>,
        label: impl Into<String>,
        lane: Option<&'static str>,
        disk_heavy: bool,
        ctrl: TaskControl,
        f: F,
    ) -> bool
    where
        F: FnOnce(TaskControl, Sender<M>) + Send + 'static,
    {
        self.spawn_inner(key.into(), label.into(), lane, disk_heavy, Some(ctrl), f)
    }

    fn spawn_inner<F>(
        &mut self,
        key: String,
        label: String,
        lane: Option<&'static str>,
        disk_heavy: bool,
        ctrl: Option<TaskControl>,
        f: F,
    ) -> bool
    where
        F: FnOnce(TaskControl, Sender<M>) + Send + 'static,
    {
        if self.has(&key) {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let job_ctrl = ctrl.clone().unwrap_or_default();
        let spec = TaskSpec {
            view: self.view,
            label: label.clone(),
            lane,
            disk_heavy,
        };
        let id = self
            .hub
            .submit(spec, ctrl, Box::new(move || f(job_ctrl, tx)));
        self.tasks.push(ViewTask { id, key, label, rx });
        true
    }

    /// Recoge los mensajes de todas las tareas, anota en la agenda el ultimo avance de cada una
    /// (Centro de avisos y barra superior) y retira las que terminaron.
    pub fn drain(&mut self) -> Vec<M> {
        let hub = self.hub;
        let mut out = Vec::new();
        self.tasks.retain(|t| {
            let mut last = None;
            let alive = loop {
                match t.rx.try_recv() {
                    Ok(msg) => {
                        if let Some(p) = msg.progress() {
                            last = Some(p);
                        }
                        out.push(msg);
                    }
                    Err(TryRecvError::Empty) => break true,
                    Err(TryRecvError::Disconnected) => break false,
                }
            };
            if let Some(p) = last {
                hub.set_progress(t.id, p);
            }
            alive
        });
        out
    }

    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        !self.tasks.is_empty()
    }

    pub fn has(&self, key: &str) -> bool {
        self.tasks.iter().any(|t| t.key == key)
    }

    pub fn has_prefix(&self, prefix: &str) -> bool {
        self.tasks.iter().any(|t| t.key.starts_with(prefix))
    }

    /// Etiqueta para la barra de estado de la vista: lo que corre primero; si todo espera,
    /// lo indica.
    pub fn busy_label(&self) -> Option<String> {
        let running = self.tasks.iter().find(|t| self.hub.is_running(t.id));
        match running {
            Some(t) => {
                let extra = self.tasks.len() - 1;
                Some(if extra > 0 {
                    format!("{} (+{extra} más)", t.label)
                } else {
                    t.label.clone()
                })
            }
            None => self.tasks.first().map(|t| {
                let pos = self.hub.queue_position(t.id).unwrap_or(1);
                format!("En cola ({pos}): {}", t.label)
            }),
        }
    }

    /// Tareas de la vista en el orden en que se pidieron.
    pub fn entries(&self) -> Vec<ViewTaskState> {
        self.tasks
            .iter()
            .map(|t| {
                let running = self.hub.is_running(t.id);
                ViewTaskState {
                    key: t.key.clone(),
                    label: t.label.clone(),
                    running,
                    queue_pos: if running {
                        None
                    } else {
                        self.hub.queue_position(t.id)
                    },
                    stalled: running && self.hub.is_stalled(t.id),
                }
            })
            .collect()
    }

    /// Quita de la cola (o cancela, si ya corre) la tarea `key`.
    pub fn cancel(&self, key: &str) -> bool {
        self.tasks
            .iter()
            .find(|t| t.key == key)
            .is_some_and(|t| self.hub.cancel(t.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    fn test_hub() -> &'static TaskHub {
        Box::leak(Box::new(TaskHub::new()))
    }

    fn spec(lane: Option<&'static str>, heavy: bool) -> TaskSpec {
        TaskSpec {
            view: "prueba",
            label: "tarea".to_string(),
            lane,
            disk_heavy: heavy,
        }
    }

    impl TaskMessage for usize {}
    impl TaskMessage for &'static str {}

    #[test]
    fn scheduler_respects_limit_lanes_disk_and_order() {
        let free = spec(None, false);
        let winget = spec(Some("winget"), false);
        let disk = spec(None, true);

        // Hay lugar: arranca la primera en cola.
        assert_eq!(pick_next(&[], &[&free, &winget]), Some(0));
        // Tres en marcha: nadie mas arranca.
        assert_eq!(pick_next(&[&free, &free, &free], &[&free]), None);
        // Carril ocupado: se salta a la siguiente que si puede.
        assert_eq!(pick_next(&[&winget], &[&winget, &free]), Some(1));
        assert_eq!(pick_next(&[&winget], &[&winget]), None);
        // Dos de disco en marcha: la tercera de disco espera, la ligera no.
        assert_eq!(pick_next(&[&disk, &disk], &[&disk, &free]), Some(1));
        assert_eq!(pick_next(&[&disk], &[&disk]), Some(0));
    }

    #[test]
    fn hub_runs_at_most_three_and_queues_the_rest_in_order() {
        let view = "prueba-limite";
        let hub = test_hub();
        let (release_tx, release_rx) = channel::<()>();
        let release_rx = std::sync::Arc::new(Mutex::new(release_rx));
        let mut tasks: ViewTasks<usize> = ViewTasks::with_hub(view, hub);
        for i in 0..5 {
            let rx = std::sync::Arc::clone(&release_rx);
            assert!(tasks.spawn(
                format!("t{i}"),
                format!("tarea {i}"),
                None,
                false,
                move |tx| {
                    let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
                    let _ = tx.send(i);
                }
            ));
        }
        // Clave repetida: no se encola dos veces.
        assert!(!tasks.spawn("t0", "repetida", None, false, |_| {}));

        let mine = |snap: &[TaskInfo]| -> (usize, usize) {
            let r = snap.iter().filter(|t| t.view == view && t.running).count();
            let q = snap.iter().filter(|t| t.view == view && !t.running).count();
            (r, q)
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while mine(&hub.snapshot()) != (3, 2) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(mine(&hub.snapshot()), (3, 2));
        assert_eq!(hub.counts(), (3, 2));

        // Al liberar las tareas, las de la cola arrancan y todas entregan su resultado.
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while got.len() < 5 && Instant::now() < deadline {
            let _ = release_tx.send(());
            got.extend(tasks.drain());
            std::thread::sleep(Duration::from_millis(10));
        }
        got.sort_unstable();
        assert_eq!(got, vec![0, 1, 2, 3, 4]);
        let deadline = Instant::now() + Duration::from_secs(5);
        while tasks.is_busy() && Instant::now() < deadline {
            tasks.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!tasks.is_busy());
    }

    #[test]
    fn removing_from_queue_or_a_panic_never_leaves_the_view_busy() {
        // Carril propio ocupado por una tarea larga: la segunda queda en cola y se quita.
        let hub = test_hub();
        let (hold_tx, hold_rx) = channel::<()>();
        let mut tasks: ViewTasks<&'static str> = ViewTasks::with_hub("prueba-cola", hub);
        tasks.spawn("larga", "larga", Some("carril-prueba"), false, move |tx| {
            let _ = hold_rx.recv_timeout(Duration::from_secs(10));
            let _ = tx.send("larga");
        });
        tasks.spawn("espera", "espera", Some("carril-prueba"), false, |tx| {
            let _ = tx.send("no deberia correr");
        });
        let waiting_id = tasks.tasks[1].id;
        assert_eq!(hub.queue_position(waiting_id), Some(1));
        assert!(hub.cancel(waiting_id));
        let _ = hold_tx.send(());

        // Una tarea que falla tambien se retira sola.
        tasks.spawn("falla", "falla", None, false, |_tx| {
            panic!("fallo de prueba")
        });

        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while tasks.is_busy() && Instant::now() < deadline {
            got.extend(tasks.drain());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!tasks.is_busy());
        assert_eq!(got, vec!["larga"]);
        // La que fallo queda para el aviso de la campana, una sola vez; la quitada de la cola no.
        // (La vista ya puede estar libre un instante antes de que se anote el fallo.)
        let mut failed = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while failed.is_empty() && Instant::now() < deadline {
            failed = hub.take_failures();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(failed, vec!["falla".to_string()]);
        assert!(hub.take_failures().is_empty());
    }

    #[test]
    fn summary_mentions_running_and_queued_tasks() {
        let info = |id, running| TaskInfo {
            id,
            view: "v",
            label: format!("tarea {id}"),
            running,
            secs: 0,
            cancellable: true,
            pct: None,
            stalled: false,
            detail: String::new(),
        };
        assert_eq!(summary_label(&[]), None);
        assert_eq!(summary_label(&[info(1, true)]).as_deref(), Some("tarea 1"));
        assert_eq!(
            summary_label(&[info(1, true), info(2, true), info(3, false)]).as_deref(),
            Some("tarea 1 (+1 en marcha) | 1 en cola")
        );
        // Con porcentaje real se agrega al final, sin los puntos suspensivos.
        let mut with_pct = info(1, true);
        with_pct.label = "Limpiando temporales...".to_string();
        with_pct.pct = Some(45);
        assert_eq!(
            summary_label(&[with_pct]).as_deref(),
            Some("Limpiando temporales · 45 %")
        );
    }

    /// Mensaje de prueba que trae avance.
    struct Step(Option<u8>, &'static str);

    impl TaskMessage for Step {
        fn progress(&self) -> Option<Progress> {
            Some(Progress {
                pct: self.0,
                detail: self.1.to_string(),
            })
        }
    }

    #[test]
    fn running_task_shows_its_latest_real_progress() {
        let hub = test_hub();
        let (sent_tx, sent_rx) = channel::<()>();
        let (go_tx, go_rx) = channel::<()>();
        let mut tasks: ViewTasks<Step> = ViewTasks::with_hub("prueba-avance", hub);
        tasks.spawn("t", "Analizando...", None, false, move |tx| {
            let _ = tx.send(Step(None, "Preparando"));
            let _ = tx.send(Step(Some(45), "Revisando Documentos"));
            let _ = sent_tx.send(());
            let _ = go_rx.recv_timeout(Duration::from_secs(10));
        });
        sent_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(tasks.drain().len(), 2);
        let info = hub.snapshot().remove(0);
        assert!(info.running);
        assert_eq!(info.pct, Some(45));
        assert_eq!(info.detail, "Revisando Documentos");
        assert_eq!(
            summary_label(std::slice::from_ref(&info)).as_deref(),
            Some("Analizando · 45 %")
        );
        // Un porcentaje fuera de rango se recorta a 100.
        hub.set_progress(
            info.id,
            Progress {
                pct: Some(250),
                detail: String::new(),
            },
        );
        assert_eq!(hub.snapshot()[0].pct, Some(100));
        let _ = go_tx.send(());
    }

    #[test]
    fn a_percent_that_stays_still_marks_the_task_as_still_working() {
        // Sin porcentaje nunca cuenta como quieta: ya se ve el tramo animado normal.
        assert!(!progress_stalled(None, Duration::from_secs(60)));
        assert!(!progress_stalled(Some(18), Duration::from_millis(1900)));
        assert!(progress_stalled(Some(18), STALL_AFTER));

        let hub = test_hub();
        let (go_tx, go_rx) = channel::<()>();
        let mut tasks: ViewTasks<usize> = ViewTasks::with_hub("prueba-quieta", hub);
        tasks.spawn("t", "Analizando temporales...", None, false, move |_tx| {
            let _ = go_rx.recv_timeout(Duration::from_secs(10));
        });
        let id = tasks.tasks[0].id;
        assert!(hub.is_running(id));
        let step = |pct: Option<u8>, detail: &str| Progress {
            pct,
            detail: detail.to_string(),
        };
        let since = || hub.lock().running[0].pct_since;

        // Caso real: el motor repite 18 % mientras indexa miles de archivos.
        hub.set_progress(
            id,
            step(Some(18), "Indexando Temporales (1000 elegibles)..."),
        );
        let first = since();
        assert!(!hub.snapshot()[0].stalled);
        std::thread::sleep(Duration::from_millis(15));
        hub.set_progress(
            id,
            step(Some(18), "Indexando Temporales (2000 elegibles)..."),
        );
        assert_eq!(
            since(),
            first,
            "la misma cifra con otra etapa no reinicia la cuenta"
        );

        // Pasados 2 s con la misma cifra, la vista y el Centro de avisos lo marcan.
        if let Some(back) = first.checked_sub(Duration::from_secs(3)) {
            hub.lock().running[0].pct_since = back;
            assert!(hub.snapshot()[0].stalled);
            assert!(hub.is_stalled(id));
            assert!(tasks.entries()[0].stalled);
        }

        // Una cifra nueva reinicia la cuenta.
        hub.set_progress(id, step(Some(19), "Calculando tamaños..."));
        assert!(since() > first);
        assert!(!hub.snapshot()[0].stalled);
        assert!(!tasks.entries()[0].stalled);
        let _ = go_tx.send(());
    }

    #[test]
    fn view_lists_running_and_queued_tasks_and_cancels_by_key() {
        let hub = test_hub();
        let (release_tx, release_rx) = channel::<()>();
        let release_rx = std::sync::Arc::new(Mutex::new(release_rx));
        let mut tasks: ViewTasks<usize> = ViewTasks::with_hub("prueba-lista", hub);
        for i in 0..4 {
            let rx = std::sync::Arc::clone(&release_rx);
            tasks.spawn(
                format!("t{i}"),
                format!("tarea {i}"),
                None,
                false,
                move |tx| {
                    let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
                    let _ = tx.send(i);
                },
            );
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while tasks.entries().iter().filter(|t| t.running).count() < 3 && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let entries = tasks.entries();
        assert_eq!(entries.iter().filter(|t| t.running).count(), 3);
        let waiting: Vec<&ViewTaskState> = entries.iter().filter(|t| !t.running).collect();
        assert_eq!(waiting.len(), 1);
        assert_eq!(waiting[0].key, "t3");
        assert_eq!(waiting[0].queue_pos, Some(1));

        // Quitar de la cola: la tarea desaparece sin correr.
        assert!(tasks.cancel("t3"));
        assert!(!tasks.cancel("no-existe"));
        let mut got = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        while tasks.is_busy() && Instant::now() < deadline {
            let _ = release_tx.send(());
            got.extend(tasks.drain());
            std::thread::sleep(Duration::from_millis(10));
        }
        got.sort_unstable();
        assert_eq!(got, vec![0, 1, 2]);
    }

    #[test]
    fn elapsed_time_reads_naturally() {
        assert_eq!(format_elapsed(45), "45 s");
        assert_eq!(format_elapsed(185), "3 min 05 s");
        assert_eq!(format_elapsed(3720), "1 h 02 min");
    }
}
