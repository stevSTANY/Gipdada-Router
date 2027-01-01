//! Historique de la box (trafic, signal de la fibre, appareils) et liste des coupures d'Internet. Ne se remplit que pendant que l'app tourne.
use super::*;
use std::sync::{atomic::{AtomicBool, Ordering}, Mutex, MutexGuard};

const JOUR: u64 = 86_400;
/// Les courbes montrent 7 jours ; les coupures restent trois mois, le temps d'une réclamation.
const GARDE_POINTS: u64 = 7 * JOUR;
const GARDE_COUPURES: u64 = 90 * JOUR;
/// Entre deux points plus éloignés, l'app était fermée : la courbe s'interrompt.
const TROU: u64 = 20 * 60;
const PAS_VEILLE: Duration = Duration::from_secs(30);

pub fn maintenant() -> u64 { SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
/// Date et heure du PC.
pub fn date(t: u64) -> String { livebox::date(&serde_json::Value::from(iso(t as i64))) }
pub fn lire<T: serde::de::DeserializeOwned + Default>(nom: &str) -> T { dossier().and_then(|d| std::fs::read(d.join(nom)).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }

/// Une lecture de la box. Débits moyens depuis la précédente, en octets par seconde.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Point { pub t: u64, pub recu: Option<f32>, pub envoye: Option<f32>, pub fibre: Option<f32>, pub appareils: u32 }

/// `box_` : la box ne répondait pas non plus (éteinte, ou PC débranché). Ce n'est pas une panne de l'opérateur.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Coupure { pub debut: u64, pub fin: Option<u64>, pub box_: bool }

/// Ce que voit la veille à un instant.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Vue { Bon, Coupe, SansBox }

#[derive(Default)]
struct Veille { /** Dernier passage. */ vu: u64, /** Coupure en cours. */ ouverte: bool }

impl Veille {
    /// Vrai si la liste a changé.
    fn noter(&mut self, l: &mut Vec<Coupure>, t: u64, v: Vue) -> bool {
        let avant = std::mem::replace(&mut self.vu, t);
        // PC en veille ou app fermée : on ne sait pas ce qui s'est passé entre les deux.
        let mut change = false;
        if self.ouverte && t.saturating_sub(avant) > 180 { if let Some(c) = l.first_mut() { c.fin = Some(avant); } (self.ouverte, change) = (false, true); }
        let meme = self.ouverte && l.first().is_some_and(|c| c.box_ == (v == Vue::SansBox));
        if v != Vue::Bon && meme { return change; }
        if self.ouverte { if let Some(c) = l.first_mut() { c.fin = Some(t); } (self.ouverte, change) = (false, true); }
        if v != Vue::Bon { l.insert(0, Coupure { debut: t, fin: None, box_: v == Vue::SansBox }); (self.ouverte, change) = (true, true); }
        change
    }
}

fn regarder(connue: Option<std::net::Ipv4Addr>) -> Vue {
    if diagnostic::internet() { return Vue::Bon; }
    match reseau::passerelle().or(connue) { Some(ip) if diagnostic::box_repond(ip) => Vue::Coupe, _ => Vue::SansBox }
}

pub struct Historique {
    /// Identifiant de la box → ses points, du plus ancien au plus récent.
    points: HashMap<String, Vec<Point>>,
    compteurs: HashMap<String, (u64, u64, u64)>,
    garder: bool,
    coupures: Arc<Mutex<Vec<Coupure>>>,
    /// Vrai tant que le fil de surveillance doit tourner.
    veille: Option<Arc<AtomicBool>>,
    semaine: bool,
}

fn liste(c: &Mutex<Vec<Coupure>>) -> MutexGuard<'_, Vec<Coupure>> { c.lock().unwrap_or_else(|e| e.into_inner()) }
fn ecrire_coupures(l: &[Coupure]) { let l = l.to_vec(); disque::plus_tard(move || { let _ = ecrire("coupures.json", &l); }); }

/// Octets passés par le port Internet ; sans lui, par tous les ports câblés, vus des appareils.
fn compteur(l: &[Prise]) -> Option<(u64, u64)> {
    if l.is_empty() { return None; }
    if let Some(w) = l.iter().find(|p| p.nom.to_lowercase().contains("wan")) { return Some((w.recu, w.envoye)); }
    Some((l.iter().map(|p| p.envoye).sum(), l.iter().map(|p| p.recu).sum()))
}

impl Historique {
    pub fn new(garder: bool) -> Self {
        let mut c: Vec<Coupure> = lire("coupures.json");
        c.retain(|c| c.debut + GARDE_COUPURES > maintenant());
        Self { points: if garder { lire("historique.json") } else { HashMap::new() }, compteurs: HashMap::new(), garder, coupures: Arc::new(Mutex::new(c)), veille: None, semaine: false }
    }

    /// Une lecture complète vient d'arriver.
    pub fn noter(&mut self, id: &str, e: &Etat, t: u64) {
        let debit = compteur(&e.prises).and_then(|(r, v)| {
            let (ta, ra, va) = self.compteurs.insert(id.into(), (t, r, v))?;
            let s = t.checked_sub(ta).filter(|s| *s >= 20)? as f32;
            // Compteur reparti de zéro : ce point n'a pas de débit.
            Some((r.checked_sub(ra)? as f32 / s, v.checked_sub(va)? as f32 / s))
        });
        let fibre = e.info("Signal fibre reçu").split(' ').next().and_then(|x| x.parse().ok());
        let l = self.points.entry(id.into()).or_default();
        if l.last().is_some_and(|p| t < p.t + 20) { return; }
        l.push(Point { t, recu: debit.map(|d| d.0), envoye: debit.map(|d| d.1), fibre, appareils: e.clients.iter().filter(|c| c.actif).count() as u32 });
        l.retain(|p| p.t + GARDE_POINTS > t && p.t <= t);
        if self.garder { let p = self.points.clone(); disque::plus_tard(move || { let _ = ecrire("historique.json", &p); }); }
    }

    pub fn oublier(&mut self, id: &str) { if self.points.remove(id).is_some() && self.garder { let _ = ecrire("historique.json", &self.points); } }

    fn effacer() { disque::finir(); if let Some(d) = dossier() { let _ = std::fs::remove_file(d.join("historique.json")); } }
    /// Non : le fichier est effacé, les courbes ne vivent plus que le temps de la fenêtre.
    pub fn garder(&mut self, oui: bool) { self.garder = oui; if oui { let _ = ecrire("historique.json", &self.points); } else { Self::effacer(); } }

    /// Lance ou arrête la surveillance. `connue` : la box d'après l'app.
    pub fn surveiller(&mut self, oui: bool, connue: Option<std::net::Ipv4Addr>, reveiller: impl Fn() + Send + 'static) {
        if oui == self.veille.is_some() { return; }
        if let Some(v) = self.veille.take() { v.store(false, Ordering::Relaxed); return; }
        let (tourne, l) = (Arc::new(AtomicBool::new(true)), self.coupures.clone());
        self.veille = Some(tourne.clone());
        thread::spawn(move || {
            let mut v = Veille::default();
            while tourne.load(Ordering::Relaxed) {
                // Un raté isolé n'est pas une coupure : on regarde une deuxième fois.
                let mut vue = regarder(connue);
                if vue != Vue::Bon && !v.ouverte { thread::sleep(Duration::from_secs(4)); vue = regarder(connue); }
                if !tourne.load(Ordering::Relaxed) { break; }
                let change = { let mut l = liste(&l); let c = v.noter(&mut l, maintenant(), vue); if c { ecrire_coupures(&l); } c };
                if change {
                    let s = tr("Coupures", "Outages");
                    match vue { Vue::Bon => noter(Niveau::Ok, s, tr("Internet est revenu", "The Internet is back")), Vue::Coupe => noter(Niveau::Erreur, s, tr("Internet est coupé", "The Internet is down")), Vue::SansBox => noter(Niveau::Erreur, s, tr("La box ne répond plus", "The router no longer answers")) }
                    reveiller();
                }
                // Plus souvent pendant une coupure : sa fin est notée à quelques secondes près.
                let fin = Instant::now() + if v.ouverte { Duration::from_secs(5) } else { PAS_VEILLE };
                while Instant::now() < fin && tourne.load(Ordering::Relaxed) { thread::sleep(Duration::from_millis(500)); }
            }
            // Arrêt demandé pendant une coupure : sa fin n'est pas connue au-delà d'ici.
            if v.ouverte { let mut l = liste(&l); if let Some(c) = l.first_mut() { c.fin = Some(v.vu); } ecrire_coupures(&l); }
        });
    }

    #[cfg(debug_assertions)]
    pub fn simuler(&mut self, id: &str) {
        let t = maintenant();
        // Trois heures manquent : l'app était fermée.
        self.points.insert(id.into(), (0..2016u64).rev().filter(|i| !(150..186).contains(i)).map(|i| { let x = i as f32; let jour = ((x / 288.0 * std::f32::consts::TAU).sin() + 1.2) / 2.2;
            Point { t: t - i * 300, recu: Some(6e6 * jour * (1.0 + (x * 0.7).sin() * 0.6)), envoye: Some(9e5 * jour * (1.0 + (x * 0.4).cos() * 0.5)), fibre: Some(-19.4 + (x / 90.0).sin() * 0.5), appareils: (14.0 + jour * 12.0) as u32 } }).collect());
        *liste(&self.coupures) = vec![Coupure { debut: t - 9000, fin: Some(t - 8240), box_: false }, Coupure { debut: t - 2 * JOUR, fin: Some(t - 2 * JOUR + 41), box_: false }, Coupure { debut: t - 4 * JOUR, fin: Some(t - 4 * JOUR + 190), box_: true }];
    }
}

impl Drop for Historique { fn drop(&mut self) { if let Some(v) = &self.veille { v.store(false, Ordering::Relaxed); } } }

pub fn duree(s: u64) -> String { match s { 0..=59 => format!("{s} s"), 60..=3599 => format!("{} min {:02} s", s / 60, s % 60), 3600..=86399 => format!("{} h {:02} min", s / 3600, s % 3600 / 60), _ => f!("{} j {:02} h" => "{} d {:02} h", s / JOUR, s % JOUR / 3600) } }

/// Liste des coupures pour Excel. `t` sert à celle qui dure encore.
fn csv_coupures(l: &[Coupure], t: u64) -> Vec<Vec<String>> {
    std::iter::once([tr("Début", "Start"), tr("Fin", "End"), tr("Durée", "Duration"), tr("Durée (secondes)", "Duration (seconds)"), tr("Origine", "Cause")].map(String::from).to_vec())
        .chain(l.iter().map(|c| { let d = c.fin.unwrap_or(t).saturating_sub(c.debut); vec![date(c.debut), c.fin.map_or(tr("en cours", "ongoing").into(), date), duree(d), d.to_string(), origine(c).into()] })).collect()
}
fn origine(c: &Coupure) -> &'static str { if c.box_ { tr("Box injoignable depuis ce PC", "Router unreachable from this PC") } else { tr("Internet coupé, box allumée", "Internet down, router on") } }

/// Haut de l'axe : un chiffre rond au-dessus de la plus grande valeur.
fn rond(max: f64) -> f64 {
    if max <= 0.0 { return 1.0; }
    let p = 10f64.powf(max.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * p).find(|x| *x >= max * 0.999).unwrap_or(max)
}

/// Une ou deux courbes sur le même axe. `t0..t1` en secondes ; un trou dans les relevés coupe le trait.
fn courbes(ui: &mut egui::Ui, (t0, t1): (u64, u64), (bas, haut): (f64, f64), series: &[(&str, Color32, Vec<(u64, f64)>)], ecrire: &dyn Fn(f64) -> String) {
    use egui::{pos2, vec2, Align2, FontId, Stroke};
    let (r, rep) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), egui::Sense::hover());
    let p = ui.painter_at(r);
    let police = FontId::proportional(12.0);
    let z = egui::Rect::from_min_max(pos2(r.left() + 74.0, r.top() + 8.0), pos2(r.right() - 8.0, r.bottom() - 20.0));
    let x = |t: u64| z.left() + (t.saturating_sub(t0) as f32 / (t1 - t0).max(1) as f32) * z.width();
    let y = |v: f64| z.bottom() - ((v - bas) / (haut - bas).max(1e-9)).clamp(0.0, 1.0) as f32 * z.height();
    for k in 0..3 { let v = bas + (haut - bas) * k as f64 / 2.0; p.hline(z.x_range(), y(v), Stroke::new(1.0_f32, voile(if k == 0 { 40 } else { 18 }))); p.text(pos2(z.left() - 8.0, y(v)), Align2::RIGHT_CENTER, ecrire(v), police.clone(), encre(165)); }
    for k in 0..=6 {
        let t = t0 + (t1 - t0) * k / 6;
        let d = date(t);
        let etiquette = if t1 - t0 > JOUR { d.get(..5) } else { d.get(11..) }.unwrap_or("").to_string();
        p.text(pos2(x(t), z.bottom() + 4.0), if k == 0 { Align2::LEFT_TOP } else if k == 6 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP }, etiquette, police.clone(), encre(165));
    }
    for (_, c, l) in series {
        // Jamais plus d'un point par pixel : 7 jours en comptent 2 000.
        let pas = ((t1 - t0) as f32 / z.width().max(1.0)) as u64;
        let mut trait_: Vec<egui::Pos2> = vec![];
        let mut avant = 0;
        let poser = |v: &mut Vec<egui::Pos2>| { if v.len() == 1 { p.circle_filled(v[0], 2.0, *c); } else if v.len() > 1 { p.add(egui::Shape::line(std::mem::take(v), Stroke::new(2.0_f32, *c))); } v.clear(); };
        for (t, v) in l { if *t < t0 { continue; } if *t > avant + TROU.max(pas * 2) { poser(&mut trait_); } else if !trait_.is_empty() && *t < avant + pas { continue; } trait_.push(pos2(x(*t), y(*v))); avant = *t; }
        poser(&mut trait_);
    }
    let Some(s) = rep.hover_pos().filter(|s| z.expand(6.0).contains(*s)) else { return };
    let t = t0 + (((s.x - z.left()) / z.width()).clamp(0.0, 1.0) * (t1 - t0) as f32) as u64;
    let proche = |l: &[(u64, f64)]| l.iter().min_by_key(|q| q.0.abs_diff(t)).copied().filter(|q| q.0.abs_diff(t) < TROU.max((t1 - t0) / 200));
    let vus: Vec<(&str, Color32, (u64, f64))> = series.iter().filter_map(|(n, c, l)| Some((*n, *c, proche(l)?))).collect();
    let Some(t) = vus.first().map(|v| v.2.0) else { return };
    p.vline(x(t), z.y_range(), Stroke::new(1.0_f32, encre(140)));
    for (_, c, (t, v)) in &vus { p.circle(pos2(x(*t), y(*v)), 4.5, *c, Stroke::new(2.0_f32, fond_bulle())); }
    rep.on_hover_ui_at_pointer(|ui| { ui.set_min_width(140.0); ui.label(RichText::new(date(t)).small().weak()); for (n, c, (_, v)) in &vus { ui.horizontal(|ui| { point(ui, *c); if !n.is_empty() { ui.label(RichText::new(*n).weak()); } ui.strong(ecrire(*v)); }); } });
}

/// Bleu et orange, séparables aussi par les daltoniens, dans les deux thèmes.
fn couleurs() -> [Color32; 2] { if clair() { [Color32::from_rgb(0x25, 0x7d, 0xe0), Color32::from_rgb(0xf4, 0x72, 0x30)] } else { [Color32::from_rgb(0x33, 0x8c, 0xed), Color32::from_rgb(0xe7, 0x66, 0x24)] } }

impl App {
    /// Box dont on montre l'historique.
    fn suivie(&self) -> Option<usize> { self.internet_n().or_else(|| self.boite_n()) }

    /// À chaque image : range les lectures qui viennent d'arriver, et suit le réglage de surveillance.
    pub fn suivre_historique(&mut self, ctx: &egui::Context) {
        let n = self.suivie();
        for i in 0..self.fiches.len() {
            if std::mem::take(&mut self.fiches[i].neuf) && Some(i) == n { if let Some(e) = self.fiches[i].etat.clone() { let id = self.fiches[i].c.id.clone(); self.historique.noter(&id, &e, maintenant()); } }
        }
        let c = ctx.clone();
        let connue = self.sortie_ip_gardee();
        self.historique.surveiller(self.reglages.coupures, connue, move || c.request_repaint());
    }
    fn sortie_ip_gardee(&self) -> Option<std::net::Ipv4Addr> { self.sortie.1.as_deref().and_then(|x| x.parse().ok()).or_else(|| self.suivie().and_then(|i| self.fiches[i].c.ip.parse().ok())) }

    pub fn page_internet(&mut self, ui: &mut egui::Ui) {
        ui.heading("Internet");
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            self.carte_diagnostic(ui);
            self.carte_vitesse(ui);
            self.carte_coupures(ui);
            self.carte_historique(ui);
            ui.add_space(10.0);
        });
    }

    fn carte_coupures(&mut self, ui: &mut egui::Ui) {
        let l = liste(&self.historique.coupures).clone();
        let (mut change, mut exporter, mut vider) = (false, false, false);
        groupe(ui, tr("Coupures d'Internet", "Internet outages"), |ui| {
            rangee(ui, ic::HORLOGE, tr("Surveiller les coupures", "Watch for outages"), tr("Toutes les 30 secondes tant que l'app est ouverte, avec un petit signal vers Google, Quad9 et OpenDNS.", "Every 30 seconds while the app is open, with a small signal to Google, Quad9 and OpenDNS."), |ui| change = bascule(ui, self.reglages.coupures, true));
            carte(ui, |ui| {
                if l.is_empty() { ui.label(RichText::new(if self.reglages.coupures { tr("Aucune coupure vue pour l'instant.", "No outage seen so far.") } else { tr("Active la surveillance pour garder la date et la durée de chaque coupure : une preuve pour l'opérateur.", "Turn on watching to keep the date and length of each outage: proof for the provider.") }).weak()); return; }
                let t = maintenant();
                let mois: Vec<&Coupure> = l.iter().filter(|c| !c.box_ && c.debut + 30 * JOUR > t).collect();
                let total: u64 = mois.iter().map(|c| c.fin.unwrap_or(t).saturating_sub(c.debut)).sum();
                ui.horizontal(|ui| {
                    ui.label(titre(f!("Sur 30 jours : {} coupure{}, {} au total" => "Last 30 days: {} outage{}, {} in total", mois.len(), if mois.len() > 1 { "s" } else { "" }, duree(total))));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { vider = ui.button(tr("Effacer", "Erase")).clicked(); exporter = ui.button(tr("Exporter (.csv)", "Export (.csv)")).clicked(); });
                });
                egui::ScrollArea::vertical().id_salt("coupures").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| egui::Grid::new("coupures").num_columns(4).spacing([36.0, 6.0]).show(ui, |ui| {
                    for t in [tr("Début", "Start"), tr("Fin", "End"), tr("Durée", "Duration"), tr("Origine", "Cause")] { ui.strong(t); }
                    ui.end_row();
                    for c in &l {
                        ui.label(date(c.debut));
                        match c.fin { Some(f) => ui.label(date(f)), None => ui.colored_label(rouge(), tr("en cours", "ongoing")) };
                        ui.label(duree(c.fin.unwrap_or(t).saturating_sub(c.debut)));
                        ui.label(RichText::new(origine(c)).weak());
                        ui.end_row();
                    }
                }));
            });
            self.fichier_enregistre(ui);
        });
        if exporter { self.telecharge = Some(export::csv(tr("Coupures Internet", "Internet outages"), &csv_coupures(&l, maintenant()))); }
        // Une coupure en cours reste : la surveillance la terminera.
        if vider { let mut l = liste(&self.historique.coupures); l.retain(|c| c.fin.is_none()); ecrire_coupures(&l); }
        if change { self.reglages.coupures = !self.reglages.coupures; self.ecrire_reglages(); }
    }

    fn carte_historique(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.suivie() else { return };
        let t1 = maintenant();
        let semaine = self.historique.semaine;
        let t0 = t1 - if semaine { 7 * JOUR } else { JOUR };
        let vide = vec![];
        let l: Vec<&Point> = self.historique.points.get(&self.fiches[i].c.id).unwrap_or(&vide).iter().filter(|p| p.t >= t0).collect();
        let serie = |f: &dyn Fn(&Point) -> Option<f32>| l.iter().filter_map(|p| Some((p.t, f(p)? as f64))).collect::<Vec<_>>();
        let [a, b] = couleurs();
        let (mut sem, nom) = (semaine, self.fiches[i].c.nom.clone());
        let wan = self.fiches[i].etat.as_deref().is_some_and(|e| e.prises.iter().any(|p| p.nom.to_lowercase().contains("wan")));
        groupe(ui, "", |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(titre(f!("Historique de {nom}" => "History of {nom}")));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| for (v, t) in [(true, tr("7 jours", "7 days")), (false, "24 h")] { if choix(ui, semaine == v, true, t).clicked() { sem = v; } });
            });
            if l.len() < 2 { carte(ui, |ui| ui.label(RichText::new(tr("Les courbes se remplissent à chaque lecture de la box, toutes les 5 minutes, tant que l'app est ouverte.", "The charts fill up each time the router is read, every 5 minutes, while the app is open.")).weak())); return; }
            let (recu, envoye) = (serie(&|p| p.recu), serie(&|p| p.envoye));
            if !recu.is_empty() { carte(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(if wan { tr("Trafic Internet", "Internet traffic") } else { tr("Trafic sur les ports câblés de la box", "Traffic on the router's cable ports") });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| for (c, t) in [(b, tr("Envoi", "Upload")), (a, tr("Réception", "Download"))] { ui.label(RichText::new(t).small().weak()); point(ui, c); });
                });
                let haut = rond(recu.iter().chain(&envoye).map(|p| p.1 * 8.0).fold(0.0, f64::max)) / 8.0;
                courbes(ui, (t0, t1), (0.0, haut), &[(tr("Réception", "Download"), a, recu), (tr("Envoi", "Upload"), b, envoye)], &outils::en_direct);
            }); }
            let fibre = serie(&|p| p.fibre);
            if !fibre.is_empty() { carte(ui, |ui| {
                ui.horizontal(|ui| { ui.label(tr("Signal de la fibre", "Fibre signal")); ui.label(RichText::new(tr("bon entre -25 et -8 dBm", "good between -25 and -8 dBm")).small().weak()); });
                let (m, x) = fibre.iter().fold((0.0f64, -99.0f64), |(m, x), p| (m.min(p.1), x.max(p.1)));
                // Au moins 4 dBm de haut : une variation normale ne doit pas ressembler à une chute.
                let (m, x) = ((m - 1.0).floor(), (x + 1.0).ceil()); let x = x.max(m + 4.0);
                courbes(ui, (t0, t1), (m, x), &[("", a, fibre)], &|v| { let t = format!("{v:.1} dBm"); if langue::anglais() { t } else { t.replace('.', ",") } });
            }); }
            let n = serie(&|p| Some(p.appareils as f32));
            carte(ui, |ui| {
                ui.label(tr("Appareils connectés", "Connected devices"));
                // Un nombre pair : le milieu de l'axe est un entier.
                let haut = (n.iter().map(|p| p.1).fold(0.0, f64::max) * 1.1 / 2.0).ceil().max(1.0) * 2.0;
                courbes(ui, (t0, t1), (0.0, haut), &[("", a, n)], &|v| format!("{v:.0}"));
            });
        });
        self.historique.semaine = sem;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coupures_et_leur_duree() {
        let (mut v, mut l) = (Veille::default(), vec![]);
        assert!(!v.noter(&mut l, 1000, Vue::Bon) && l.is_empty());
        assert!(v.noter(&mut l, 1030, Vue::Coupe));
        assert!(!v.noter(&mut l, 1040, Vue::Coupe));
        assert!(v.noter(&mut l, 1100, Vue::Bon));
        assert_eq!(l, [Coupure { debut: 1030, fin: Some(1100), box_: false }]);
        // La box s'éteint pendant une coupure : deux lignes, chacune avec son origine.
        v.noter(&mut l, 1130, Vue::Coupe); v.noter(&mut l, 1140, Vue::SansBox); v.noter(&mut l, 1150, Vue::Bon);
        assert_eq!(l[..2], [Coupure { debut: 1140, fin: Some(1150), box_: true }, Coupure { debut: 1130, fin: Some(1140), box_: false }]);
        // Le PC s'endort pendant une coupure : on ne compte pas la nuit.
        v.noter(&mut l, 1200, Vue::Coupe); v.noter(&mut l, 1205, Vue::Coupe); v.noter(&mut l, 40_000, Vue::Bon);
        assert_eq!(l[0].fin, Some(1205));
    }

    #[test]
    fn debit_moyen_entre_deux_lectures() {
        let e = |r, v, fibre: &str| Etat { prises: vec![Prise { nom: "eth_wan".into(), recu: r, envoye: v, ..Default::default() }], infos: vec![("Signal fibre reçu".into(), fibre.into())], ..Default::default() };
        let mut h = Historique { points: HashMap::new(), compteurs: HashMap::new(), garder: false, coupures: Default::default(), veille: None, semaine: false };
        h.noter("a", &e(1000, 500, "-21.9 dBm (bon)"), 1000);
        h.noter("a", &e(301_000, 30_500, ""), 1300);
        h.noter("a", &e(10, 10, ""), 1600); // la box a redémarré
        let l = &h.points["a"];
        assert_eq!((l[0].recu, l[0].fibre, l[1].recu, l[1].envoye, l[1].fibre, l[2].recu), (None, Some(-21.9), Some(1000.0), Some(100.0), None, None));
        h.noter("a", &e(20, 20, ""), 1600 + GARDE_POINTS);
        assert_eq!(h.points["a"].len(), 1);
    }

    #[test]
    fn axes_et_durees() {
        assert_eq!([rond(0.0), rond(7.2e6), rond(1e6), rond(130.0)], [1.0, 1e7, 1e6, 200.0]);
        assert_eq!([duree(41), duree(760), duree(3700)], ["41 s", "12 min 40 s", "1 h 01 min"]);
    }
}
