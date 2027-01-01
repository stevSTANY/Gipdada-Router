//! Test de débit : télécharge puis envoie des données sans contenu vers le serveur de test public de Cloudflare.
use super::*;
use std::{io::Read, sync::atomic::{AtomicBool, AtomicU64, Ordering}};

const SERVEUR: &str = "https://speed.cloudflare.com";
/// Temps de chaque mesure, et début ignoré : une connexion met un moment à atteindre sa vitesse.
const DUREE: Duration = Duration::from_secs(8);
const ELAN: Duration = Duration::from_secs(2);
const FILS: usize = 6;
const GARDES: usize = 100;

/// Débits en octets par seconde, temps en millisecondes.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Essai { pub t: u64, pub recu: f64, pub envoye: f64, pub ms: f64 }

enum Evt { Phase(usize, f64, f32), Fini(Res<Essai>) }

pub struct Vitesse { rx: Option<Receiver<Evt>>, stop: Arc<AtomicBool>, /** (étape, octets par seconde, avancement) */ phase: (usize, f64, f32), pub essais: Vec<Essai>, pub erreur: Option<String> }

/// Lecture sans fin qui compte ce qui part, et s'arrête à l'heure.
struct Envoi<'a> { reste: u64, compte: &'a AtomicU64, fin: Instant, stop: &'a AtomicBool }
impl Read for Envoi<'_> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        if Instant::now() > self.fin || self.stop.load(Ordering::Relaxed) { return Err(std::io::ErrorKind::TimedOut.into()); }
        let n = (b.len() as u64).min(self.reste) as usize;
        b[..n].fill(0x30);
        self.reste -= n as u64;
        self.compte.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(Duration::from_secs(5)).timeout_write(Duration::from_secs(5)).user_agent(NOM).build() }

/// Plusieurs connexions à la fois pendant `DUREE`. Rend les octets par seconde, sans compter l'élan.
fn mesurer(envoi: bool, stop: &Arc<AtomicBool>, dire: &dyn Fn(f64, f32)) -> Res<f64> {
    let compte = AtomicU64::new(0);
    let debut = Instant::now();
    let fin = debut + DUREE;
    let (mut depart, mut dernier) = ((debut, 0u64), 0.0);
    let erreur = std::sync::Mutex::new(None::<String>);
    thread::scope(|s| {
        for _ in 0..FILS { s.spawn(|| {
            let a = agent();
            let mut rates = 0;
            while Instant::now() < fin && !stop.load(Ordering::Relaxed) && rates < 3 {
                if envoi {
                    const MORCEAU: u64 = 25_000_000;
                    let r = a.post(&format!("{SERVEUR}/__up")).set("Content-Type", "application/octet-stream").set("Content-Length", &MORCEAU.to_string()).send(Envoi { reste: MORCEAU, compte: &compte, fin, stop });
                    if let Err(x) = r { if Instant::now() < fin { rates += 1; *erreur.lock().unwrap() = Some(x.to_string()); } }
                } else { match a.get(&format!("{SERVEUR}/__down?bytes=50000000")).call() {
                    Ok(r) => { let (mut l, mut b) = (r.into_reader(), vec![0u8; 128 * 1024]);
                        while Instant::now() < fin && !stop.load(Ordering::Relaxed) { match l.read(&mut b) { Ok(0) => break, Ok(n) => { compte.fetch_add(n as u64, Ordering::Relaxed); } Err(_) => { rates += 1; break; } } } }
                    Err(x) => { rates += 1; *erreur.lock().unwrap() = Some(x.to_string()); }
                } }
            }
        }); }
        while Instant::now() < fin && !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(200));
            let (t, n) = (Instant::now(), compte.load(Ordering::Relaxed));
            if t < debut + ELAN { depart = (t, n); dernier = n as f64 / (t - debut).as_secs_f64(); } else if t > depart.0 { dernier = (n - depart.1) as f64 / (t - depart.0).as_secs_f64(); }
            dire(dernier, ((t - debut).as_secs_f32() / DUREE.as_secs_f32()).min(1.0));
        }
    });
    if dernier <= 0.0 { let x = erreur.into_inner().unwrap().unwrap_or_default(); return Err(f!("le serveur de test ne répond pas{}" => "the test server does not answer{}", if x.is_empty() { x } else { format!(" ({x})") })); }
    Ok(dernier)
}

/// Le milieu de plusieurs allers-retours : ouvrir une connexion en prend un seul, sans le temps de travail du serveur.
fn reponse() -> Res<f64> {
    use std::net::{TcpStream, ToSocketAddrs};
    let echec = |x: std::io::Error| f!("le serveur de test ne répond pas ({x})" => "the test server does not answer ({x})");
    let a = SERVEUR.trim_start_matches("https://").to_owned() + ":443";
    let vers = a.to_socket_addrs().map_err(echec)?.min_by_key(|a| a.is_ipv6()).ok_or(tr("adresse introuvable", "address not found"))?;
    let mut l = vec![];
    for _ in 0..10 { let t = Instant::now(); TcpStream::connect_timeout(&vers, Duration::from_secs(3)).map_err(echec)?; l.push(t.elapsed().as_secs_f64() * 1000.0); }
    l.sort_by(f64::total_cmp);
    Ok(l[l.len() / 2])
}

impl Vitesse {
    pub fn new() -> Self { Self { rx: None, stop: Default::default(), phase: Default::default(), essais: historique::lire("vitesse.json"), erreur: None } }
    pub fn encours(&self) -> bool { self.rx.is_some() }

    fn lancer(&mut self, reveiller: impl Fn() + Send + 'static) {
        if self.encours() { return; }
        let (tx, rx) = channel();
        self.stop = Default::default();
        (self.rx, self.erreur, self.phase) = (Some(rx), None, (0, 0.0, 0.0));
        let stop = self.stop.clone();
        thread::spawn(move || {
            let essai = || -> Res<Essai> {
                let dire = |n: usize| { let (tx, r) = (&tx, &reveiller); move |v: f64, p: f32| { let _ = tx.send(Evt::Phase(n, v, p)); r(); } };
                dire(0)(0.0, 0.0);
                let ms = reponse()?;
                let recu = mesurer(false, &stop, &dire(1))?;
                let envoye = mesurer(true, &stop, &dire(2))?;
                Ok(Essai { t: historique::maintenant(), recu, envoye, ms })
            };
            let r = essai();
            let _ = tx.send(Evt::Fini(r));
            reveiller();
        });
    }

    pub fn suivre(&mut self) {
        while let Some(e) = self.rx.as_ref().and_then(|r| r.try_recv().ok()) {
            match e {
                Evt::Phase(n, v, p) => self.phase = (n, v, p),
                Evt::Fini(r) => {
                    self.rx = None;
                    if self.stop.load(Ordering::Relaxed) { continue; }
                    let source = tr("Test de débit", "Speed test");
                    match r {
                        Ok(e) => {
                            noter(Niveau::Ok, source, f!("Réception {}, envoi {}, réponse en {:.0} ms" => "Download {}, upload {}, response in {:.0} ms", outils::en_direct(e.recu), outils::en_direct(e.envoye), e.ms));
                            self.essais.insert(0, e);
                            self.essais.truncate(GARDES);
                            self.ecrire();
                        }
                        Err(x) => { noter(Niveau::Erreur, source, &x); self.erreur = Some(x); }
                    }
                }
            }
        }
    }

    fn ecrire(&self) { let l = self.essais.clone(); disque::plus_tard(move || { let _ = ecrire("vitesse.json", &l); }); }
}

/// La fenêtre se ferme : le test s'arrête tout de suite.
impl Drop for Vitesse { fn drop(&mut self) { self.stop.store(true, Ordering::Relaxed); } }

impl App {
    pub fn carte_vitesse(&mut self, ui: &mut egui::Ui) {
        let (mut lancer, mut vider) = (false, false);
        let max = self.internet_n().and_then(|i| self.fiches[i].etat.as_deref()).map(|e| e.info("Débit descendant max").to_string()).filter(|x| !x.is_empty());
        let v = &self.vitesse;
        groupe(ui, tr("Test de débit", "Speed test"), |ui| carte(ui, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 46.0), egui::Layout::left_to_right(egui::Align::Min), |ui| {
                let e = v.essais.first();
                let (n, direct, _) = v.phase;
                let cours = v.encours();
                // Pendant le test, la valeur en cours ; ce qui n'est pas encore mesuré attend.
                let val = |k: usize, fini: Option<String>| if cours { if n == k && direct > 0.0 { outils::en_direct(direct) } else if n == k { "…".into() } else if n > k { "✓".into() } else { "–".into() } } else { fini.unwrap_or("–".into()) };
                for (k, i, t, x) in [(1, ic::DESCEND, tr("Réception", "Download"), val(1, e.map(|e| outils::en_direct(e.recu)))), (2, ic::MONTE, tr("Envoi", "Upload"), val(2, e.map(|e| outils::en_direct(e.envoye)))), (0, ic::HORLOGE, tr("Temps de réponse", "Response time"), val(0, e.map(|e| format!("{:.0} ms", e.ms))))] {
                    ui.allocate_ui_with_layout(egui::vec2(150.0, 46.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_min_width(150.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| { ui.label(icone(i, 13.0).color(accent())); ui.label(RichText::new(t).small().weak()); });
                        if x == "✓" { ui.label(icone(ic::BIEN, 16.0).color(vert())); } else { ui.label(RichText::new(x).font(egui::FontId::new(19.0, gras())).color(encre(if cours && n != k { 130 } else { 255 }))); }
                    });
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if cours { if ui.button(tr("Arrêter", "Stop")).clicked() { v.stop.store(true, Ordering::Relaxed); } ui.spinner(); }
                    else { lancer = ui.add(principal(tr("Mesurer", "Measure"))).clicked(); }
                });
            });
            if v.encours() { ui.add(egui::ProgressBar::new((v.phase.0 as f32 - 1.0).max(0.0) / 2.0 + if v.phase.0 > 0 { v.phase.2 / 2.0 } else { 0.0 }).desired_height(4.0).fill(accent())); }
            if let Some(x) = &v.erreur { ui.colored_label(rouge(), f!("Test impossible : {x}" => "Test failed: {x}")); }
            ui.label(RichText::new(tr("Vitesse de ce PC jusqu'à Internet, avec le serveur public de Cloudflare. Le test remplit la connexion pendant 20 secondes, et peut consommer plus de 1 Go sur une fibre rapide.", "Speed from this PC to the Internet, using Cloudflare's public server. The test fills the connection for 20 seconds, and may use over 1 GB on fast fibre.")).small().weak());
            if let Some(m) = max { ui.label(RichText::new(f!("Ta box annonce jusqu'à {m} pour toute la maison." => "Your router reports up to {m} for the whole home.")).small().weak()); }
            if v.essais.len() < 2 { return; }
            ui.separator();
            ui.horizontal(|ui| { ui.label(titre(tr("Anciens résultats", "Past results"))); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| vider = ui.button(tr("Effacer", "Erase")).clicked()); });
            egui::ScrollArea::vertical().id_salt("essais").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| egui::Grid::new("essais").num_columns(4).spacing([36.0, 6.0]).show(ui, |ui| {
                for t in [tr("Date", "Date"), tr("Réception", "Download"), tr("Envoi", "Upload"), tr("Réponse", "Response")] { ui.strong(t); }
                ui.end_row();
                for e in &v.essais { ui.label(RichText::new(historique::date(e.t)).weak()); ui.label(outils::en_direct(e.recu)); ui.label(outils::en_direct(e.envoye)); ui.label(format!("{:.0} ms", e.ms)); ui.end_row(); }
            }));
        }));
        if vider { self.vitesse.essais.clear(); self.vitesse.ecrire(); }
        if lancer { let c = ui.ctx().clone(); self.vitesse.lancer(move || c.request_repaint()); }
    }
}
