//! Groupes d'appareils (« Consoles », « Enfants »…), pour agir sur tous d'un coup : Internet, réveil, ping, adresses réservées. Gardés sur ce PC.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Groupe { pub nom: String, pub macs: Vec<String> }

/// Un répéteur emporterait tous ses appareils : il n'entre pas dans un groupe. Un décodeur TV, si.
fn membre(c: &Client) -> bool { matches!(c.role(), Role::Appareil | Role::Decodeur) }

/// Commandes pour tout un groupe : seulement les appareils connus de la box et pas déjà dans l'état voulu. Ni ce PC, ni un routeur.
fn commandes(g: &Groupe, l: &[Client], bloquer: bool, gardes: &[String]) -> Vec<(String, Action)> {
    l.iter().filter(|c| g.macs.contains(&c.mac) && c.bloque != bloquer && !(bloquer && (gardes.contains(&c.ip) || !membre(c))))
        .map(|c| (nom(c), Action::Bloquer(c.mac.clone(), bloquer))).collect()
}

/// Réveil de tout un groupe, sauf les appareils de `gardes` (ce PC).
fn reveils(g: &Groupe, l: &[Client], gardes: &[String]) -> Vec<(String, Action)> {
    l.iter().filter(|c| g.macs.contains(&c.mac) && membre(c) && !gardes.contains(&c.ip)).map(|c| (nom(c), Action::Reveiller(c.mac.clone()))).collect()
}

/// Réserve à chacun l'adresse qu'il a déjà. Un appareil hors ligne est laissé : son ancienne adresse a pu être donnée à un autre.
fn a_reserver(g: &Groupe, l: &[Client], deja: &[Reservation], box_ip: &str) -> Vec<(String, Action)> {
    l.iter().filter(|c| g.macs.contains(&c.mac) && membre(c) && c.actif && ip_voisine(&c.ip, box_ip) && !deja.iter().any(|r| r.mac == c.mac || r.ip == c.ip))
        .map(|c| (format!("{} {}", nom(c), c.ip), Action::Reserver(c.mac.clone(), c.ip.clone()))).collect()
}

fn nom(c: &Client) -> String { if c.nom.is_empty() { c.mac.clone() } else { c.nom.clone() } }

/// Coupure pour un moment : quand rendre Internet, et à qui. Gardée sur le PC, pour le faire aussi après un redémarrage de l'app.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Retour { box_: String, macs: Vec<String>, fin: u64, /** Prochaine vérification, en cas d'échec. */ suite: u64, essais: u8 }

#[derive(Debug, PartialEq)]
enum Suite { Attendre, Rendre(Vec<String>), Fini, Abandon }

impl Retour {
    /// `l` : appareils de la box, seulement quand elle est connectée et n'a rien d'autre à faire.
    fn suite(&self, l: Option<&[Client]>, t: u64) -> Suite {
        let Some(l) = l.filter(|_| t >= self.fin.max(self.suite)) else { return Suite::Attendre };
        let reste: Vec<String> = l.iter().filter(|c| c.bloque && self.macs.contains(&c.mac)).map(|c| c.mac.clone()).collect();
        if reste.is_empty() { Suite::Fini } else if self.essais >= 5 { Suite::Abandon } else { Suite::Rendre(reste) }
    }
}

fn heure(t: u64) -> String { let d = historique::date(t); d.rsplit(' ').next().unwrap_or_default().into() }

/// Réponses au ping, par adresse MAC.
#[derive(Default)]
pub struct Pings { rx: Option<Receiver<(String, Option<u32>)>>, vus: HashMap<String, Option<u32>> }

impl Pings {
    fn lancer(&mut self, l: &[&Client], ctx: &egui::Context) {
        let (tx, rx) = channel();
        for c in l {
            self.vus.remove(&c.mac);
            let Ok(ip) = c.ip.parse::<std::net::Ipv4Addr>() else { continue };
            let (tx, mac, ctx) = (tx.clone(), c.mac.clone(), ctx.clone());
            thread::spawn(move || { let _ = tx.send((mac, (0..3).find_map(|_| reseau::ping(ip, 1000)))); ctx.request_repaint(); });
        }
        self.rx = Some(rx);
    }
    pub fn suivre(&mut self) {
        let Some(rx) = &self.rx else { return };
        loop { match rx.try_recv() { Ok((m, r)) => { self.vus.insert(m, r); } Err(TryRecvError::Empty) => return, Err(_) => break } }
        self.rx = None;
    }
}

/// Fenêtre d'un groupe : sa place dans la liste (None : nouveau), sa copie en cours de modification, et la recherche.
pub struct Edition { place: Option<usize>, groupe: Groupe, filtre: String }

impl App {
    fn ecrire_groupes(&self) { if let Err(x) = ecrire("groupes.json", &self.groupes) { noter(Niveau::Erreur, "App", f!("Groupes non enregistrés : {x}" => "Groups not saved: {x}")); } }

    fn ecrire_retours(&self) { if let Err(x) = ecrire("retours.json", &self.retours) { noter(Niveau::Erreur, "App", f!("Fin de la coupure non enregistrée : {x}" => "End of the cut not saved: {x}")); } }

    /// Une coupure ou un retour demandé à la main remplace ce qui était prévu pour ces appareils.
    pub fn noter_retour(&mut self, fiche: usize, l: &[Action], minutes: Option<u64>) {
        let macs: Vec<String> = l.iter().filter_map(|a| if let Action::Bloquer(m, _) = a { Some(m.clone()) } else { None }).collect();
        if macs.is_empty() || (minutes.is_none() && self.retours.is_empty()) { return; }
        let box_ = self.fiches[fiche].c.id.clone();
        for r in self.retours.iter_mut().filter(|r| r.box_ == box_) { r.macs.retain(|m| !macs.contains(m)); }
        self.retours.retain(|r| !r.macs.is_empty());
        if let Some(m) = minutes { self.retours.push(Retour { box_, macs, fin: historique::maintenant() + m * 60, ..Default::default() }); }
        self.ecrire_retours();
    }

    /// Rend Internet à la fin d'une coupure. Vérifié ensuite, et redemandé si la box a refusé.
    pub fn suivre_retours(&mut self, t: u64) {
        if self.retours.iter().all(|r| t < r.fin.max(r.suite)) { return; }
        let (avant, mut l) = (self.retours.clone(), std::mem::take(&mut self.retours));
        l.retain_mut(|r| {
            let Some(f) = self.fiches.iter_mut().find(|f| f.c.id == r.box_) else { return false };
            let pret = f.repos() && !f.ancien;
            match r.suite(f.etat.as_deref().filter(|_| pret).map(|e| &e.clients[..]), t) {
                Suite::Attendre => true,
                Suite::Fini => false,
                Suite::Abandon => { noter(Niveau::Erreur, &f.c.nom, tr("Internet n'a pas pu être rendu à la fin de la coupure : rends-le depuis la page Groupes", "The Internet could not be given back at the end of the cut: do it from the Groups page")); false }
                Suite::Rendre(macs) => {
                    (r.essais, r.suite) = (r.essais + 1, t + 60);
                    for m in macs { f.envoyer(Cmd::Agir(Action::Bloquer(m, false))); }
                    true
                }
            }
        });
        self.retours = l;
        if self.retours != avant { self.ecrire_retours(); }
    }

    /// Dans le menu d'un appareil : une case par groupe.
    pub fn cases_groupes(&mut self, ui: &mut egui::Ui, c: &Client) {
        if self.groupes.is_empty() || c.mac.is_empty() || !membre(c) || self.fiches.iter().any(|f| f.c.ip == c.ip) { return; }
        ui.separator();
        ui.horizontal(|ui| { ui.add_space(10.0); ui.label(RichText::new(tr("Groupes", "Groups")).small().weak()); });
        let mut change = false;
        for g in &mut self.groupes {
            let mut dedans = g.macs.contains(&c.mac);
            if ui.checkbox(&mut dedans, &g.nom).changed() { if dedans { g.macs.push(c.mac.clone()); } else { g.macs.retain(|m| *m != c.mac); } change = true; }
        }
        if change { self.ecrire_groupes(); }
    }

    /// Nom et adresse de chaque appareil connu, dans l'ordre des noms.
    fn tous(&self) -> Vec<Client> {
        let mut vus = std::collections::HashSet::new();
        let mut l: Vec<Client> = self.boite_n().into_iter().chain(0..self.fiches.len()).flat_map(|i| self.clients_de(i)).filter(|c| !c.mac.is_empty() && membre(c) && !self.fiches.iter().any(|f| f.c.ip == c.ip) && vus.insert(c.mac.clone())).collect();
        l.sort_by_key(|c| (c.nom.is_empty(), c.nom.to_lowercase()));
        l
    }

    pub fn page_groupes(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.heading(tr("Groupes", "Groups"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| if !self.fiches.is_empty() && ui.add(principal(tr("Nouveau groupe", "New group"))).clicked() { self.groupe = Some(Edition { place: None, groupe: Groupe::default(), filtre: String::new() }); });
        });
        ui.label(RichText::new(tr("Range tes appareils par groupe, pour couper Internet, réveiller ou tester tout le groupe d'un coup.", "Sort your devices into groups, to cut the Internet, wake up or test a whole group at once.")).weak());
        ui.add_space(4.0);
        let Some(i) = self.boite_n() else { ui.label(tr("Ajoute d'abord un routeur.", "Add a router first.")); return };
        let (k, libre, box_) = (self.fiches[i].capacites(), self.fiches[i].libre(), self.fiches[i].c.nom.clone());
        let peut = k.blocage && !k.filtre;
        if !peut { carte(ui, |ui| ui.label(RichText::new(f!("{box_} ne permet pas de couper Internet depuis l'app. Le reste marche : réveil, ping, export." => "{box_} does not let the app cut the Internet. The rest works: wake-up, ping, export.")).color(orange()))); }
        if self.groupes.is_empty() {
            carte(ui, |ui| ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.label(icone(ic::GROUPE, 40.0).color(accent()));
                ui.label(titre(tr("Aucun groupe", "No group")));
                ui.label(RichText::new(tr("Par exemple « Consoles », « Enfants » ou « Télés ».", "For example \"Consoles\", \"Kids\" or \"TVs\".")).weak());
                ui.add_space(24.0);
            }));
            return;
        }
        let (l, tous) = (self.clients_de(i), self.tous());
        let gardes: Vec<String> = self.fiches.iter().map(|f| f.c.ip.clone()).chain(reseau::cartes().into_iter().map(|c| c.0.to_string())).chain(self.sortie_ip()).collect();
        let ce_pc: Vec<String> = reseau::cartes().into_iter().map(|c| c.0.to_string()).collect();
        let (reservations, box_ip, box_id) = (self.fiches[i].etat.as_deref().map(|e| e.reservations.clone()).unwrap_or_default(), self.fiches[i].c.ip.clone(), self.fiches[i].c.id.clone());
        let (mut demande, mut editer, mut supprimer, mut voir) = (None, None, None, None);
        let (mut reveil, mut reserver, mut tester, mut exporter) = (None, None, None, None);
        self.fichier_enregistre(ui);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for (n, g) in self.groupes.iter().enumerate() {
            let membres: Vec<&Client> = tous.iter().filter(|c| g.macs.contains(&c.mac)).collect();
            let (couper, rendre) = (commandes(g, &l, true, &gardes), commandes(g, &l, false, &gardes));
            // La box réveille ceux qu'elle connaît ; sinon c'est ce PC qui envoie le signal.
            let a_reveiller = reveils(g, if k.clients { &l } else { &tous }, &ce_pc);
            let fixes = if k.dhcp { a_reserver(g, &l, &reservations, &box_ip) } else { vec![] };
            let retour = self.retours.iter().filter(|r| r.box_ == box_id && rendre.iter().any(|(_, a)| matches!(a, Action::Bloquer(m, _) if r.macs.contains(m)))).map(|r| r.fin).min();
            ui.push_id(n, |ui| carte(ui, |ui| {
                ui.horizontal(|ui| {
                    medaillon(ui, ic::GROUPE, if rendre.is_empty() { accent() } else { rouge() }, 36.0);
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(titre(&g.nom));
                        let actifs = membres.iter().filter(|c| c.actif).count();
                        let mut t = f!("{} appareil{}, {actifs} connecté{}" => "{} device{}, {actifs} connected{}", g.macs.len(), if g.macs.len() > 1 { "s" } else { "" }, if actifs > 1 && !langue::anglais() { "s" } else { "" });
                        if !rendre.is_empty() { t += &f!("  ·  Internet coupé pour {}" => "  ·  Internet cut for {}", rendre.len()); }
                        if let Some(f) = retour { t += &f!(", retour à {}" => ", back at {}", heure(f)); }
                        ui.label(RichText::new(t).small().weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        menu(ui, icone(ic::PLUS, 14.0), |ui| {
                            if peut && !couper.is_empty() {
                                for (m, t) in [(30, tr("Couper Internet 30 minutes…", "Cut the Internet for 30 minutes…")), (60, tr("Couper Internet 1 heure…", "Cut the Internet for 1 hour…")), (120, tr("Couper Internet 2 heures…", "Cut the Internet for 2 hours…"))] {
                                    if action(ui, libre, t).clicked() { demande = Some((n, true, Some(m), couper.clone())); ui.close(); }
                                }
                                ui.separator();
                            }
                            if ui.add_enabled(self.pings.rx.is_none(), egui::Button::new(tr("Tester qui répond (ping)", "Test who answers (ping)"))).clicked() { tester = Some(n); ui.close(); }
                            if !fixes.is_empty() && action(ui, libre, tr("Réserver leurs adresses IP…", "Reserve their IP addresses…")).clicked() { reserver = Some((n, fixes.clone())); ui.close(); }
                            if ui.button(tr("Exporter pour Excel (.csv)", "Export for Excel (.csv)")).clicked() { exporter = Some(n); ui.close(); }
                            ui.separator();
                            if ui.button(tr("Modifier…", "Edit…")).clicked() { editer = Some(n); ui.close(); }
                            if ui.button(RichText::new(tr("Supprimer le groupe", "Delete the group")).color(rouge())).on_hover_text(tr("Les appareils ne changent pas.", "The devices do not change.")).clicked() { supprimer = Some(n); ui.close(); }
                        });
                        if !a_reveiller.is_empty() && action(ui, libre || !k.clients, tr("Réveiller…", "Wake up…")).on_hover_text(tr("Wake-on-LAN : allume les appareils éteints qui l'acceptent", "Wake-on-LAN: turns on the sleeping devices that accept it")).clicked() { reveil = Some((n, a_reveiller.clone())); }
                        if peut {
                            if !rendre.is_empty() && action(ui, libre, tr("Rendre Internet…", "Give Internet back…")).clicked() { demande = Some((n, false, None, rendre.clone())); }
                            if !couper.is_empty() && action(ui, libre, RichText::new(tr("Couper Internet…", "Cut the Internet…")).color(rouge())).clicked() { demande = Some((n, true, None, couper.clone())); }
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| for c in &membres {
                    point(ui, if c.bloque { rouge() } else if c.actif { vert() } else { encre(160) });
                    let nom = egui::Label::new(if c.nom.is_empty() { &c.mac } else { &c.nom }).selectable(false).sense(egui::Sense::click());
                    if ui.add(nom).secondary_clicked() { voir = Some((*c).clone()); }
                    match self.pings.vus.get(&c.mac) {
                        Some(Some(ms)) => { ui.label(RichText::new(if *ms == 0 { "< 1 ms".into() } else { format!("{ms} ms") }).small().color(vert())); }
                        Some(None) => { ui.label(RichText::new(tr("pas de réponse", "no answer")).small().color(orange())).on_hover_text(tr("Éteint, en veille, ou réglé pour ne pas répondre", "Off, asleep, or set not to answer")); }
                        None => {}
                    }
                    ui.add_space(8.0);
                });
            }));
        });
        if let Some((n, l)) = reveil {
            let (noms, actions): (Vec<String>, Vec<Action>) = l.into_iter().unzip();
            if k.clients { self.demander_groupe(i, actions, f!("Envoyer un signal de réveil à « {} » ({}) ?" => "Send a wake-up signal to \"{}\" ({})?", self.groupes[n].nom, noms.join(", "))); }
            else {
                let rate = actions.iter().filter_map(|a| if let Action::Reveiller(m) = a { modele::reveiller(m).err() } else { None }).next();
                let m = match &rate { None => f!("Réveil envoyé à « {} »" => "Wake-up sent to \"{}\"", self.groupes[n].nom), Some(x) => f!("Réveil : {x}" => "Wake-up: {x}") };
                noter(if rate.is_none() { Niveau::Ok } else { Niveau::Erreur }, "App", &m);
                (self.fiches[i].message, self.fiches[i].fait_le) = (Some((rate.is_none(), m)), Instant::now());
            }
        }
        if let Some((n, l)) = reserver {
            let (noms, actions): (Vec<String>, Vec<Action>) = l.into_iter().unzip();
            self.demander_groupe(i, actions, f!("Donner toujours la même adresse aux appareils de « {} » ? {}." => "Always give the same address to the devices of \"{}\"? {}.", self.groupes[n].nom, noms.join(", ")));
        }
        if let Some(n) = tester { let m: Vec<&Client> = tous.iter().filter(|c| self.groupes[n].macs.contains(&c.mac)).collect(); self.pings.lancer(&m, ui.ctx()); }
        if let Some(n) = exporter { let g = &self.groupes[n]; let m: Vec<Client> = tous.iter().filter(|c| g.macs.contains(&c.mac)).cloned().collect(); self.telecharge = Some(export::csv(&g.nom, &self.table(&m))); }
        if let Some((n, bloquer, minutes, l)) = demande {
            let (noms, actions): (Vec<String>, Vec<Action>) = l.into_iter().unzip();
            let (nom, liste) = (&self.groupes[n].nom, noms.join(", "));
            let t = if let Some(m) = minutes { f!("Couper Internet à « {nom} » pendant {m} minutes ({} appareils : {liste}) ? Laisse l'app ouverte : fermée à ce moment-là, elle rendra Internet à son prochain lancement." => "Cut the Internet for \"{nom}\" for {m} minutes ({} devices: {liste})? Keep the app open: if it is closed at that time, it gives the Internet back the next time it starts.", noms.len()) }
                else if bloquer { f!("Couper Internet à « {nom} » ({} appareils : {liste}) ? Ils restent joignables dans la maison." => "Cut the Internet for \"{nom}\" ({} devices: {liste})? They can still be reached at home.", noms.len()) }
                else { f!("Rendre Internet à « {nom} » ({} appareils : {liste}) ?" => "Give the Internet back to \"{nom}\" ({} devices: {liste})?", noms.len()) };
            self.demander_groupe(i, actions, t);
            if let Some(d) = &mut self.demande { d.minutes = minutes; }
        }
        if let Some(c) = voir { let ip = c.ip.clone(); self.detail = Some((c, ip)); }
        if let Some(n) = editer { self.groupe = Some(Edition { place: Some(n), groupe: self.groupes[n].clone(), filtre: String::new() }); }
        if let Some(n) = supprimer { self.groupes.remove(n); self.ecrire_groupes(); }
    }

    /// Une seule confirmation pour toutes ces commandes.
    fn demander_groupe(&mut self, fiche: usize, mut l: Vec<Action>, t: String) {
        if l.is_empty() { return; }
        let premiere = l.remove(0);
        self.demander(premiere, t);
        if let Some(d) = &mut self.demande { (d.fiche, d.suite) = (fiche, l); }
    }

    pub fn boite_groupe(&mut self, ctx: &egui::Context) {
        let Some(mut e) = self.groupe.take() else { return };
        let tous = self.tous();
        let (mut ok, mut fin) = (false, false);
        let m = dialogue("groupe", ctx).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(if e.place.is_some() { tr("Modifier le groupe", "Edit the group") } else { tr("Nouveau groupe", "New group") });
            let champ = ui.add(champ_texte(&mut e.groupe.nom).hint_text(tr("Nom, par exemple Consoles", "Name, for example Consoles")).char_limit(40).desired_width(460.0));
            if e.groupe.nom.is_empty() && ui.memory(|m| m.focused().is_none()) { champ.request_focus(); }
            ui.horizontal(|ui| { ui.label(f!("{} choisi{}" => "{} selected{}", e.groupe.macs.len(), if e.groupe.macs.len() > 1 && !langue::anglais() { "s" } else { "" })); ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(champ_texte(&mut e.filtre).hint_text(tr("Rechercher", "Search")).desired_width(200.0))); });
            let q = palette::simple(&e.filtre);
            egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, false]).show(ui, |ui| for c in tous.iter().filter(|c| q.is_empty() || palette::simple(&format!("{} {} {}", c.nom, c.ip, c.mac)).contains(&q)) {
                let mut dedans = e.groupe.macs.contains(&c.mac);
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut dedans, if c.nom.is_empty() { tr("(sans nom)", "(no name)") } else { &c.nom }).changed() { if dedans { e.groupe.macs.push(c.mac.clone()); } else { e.groupe.macs.retain(|m| *m != c.mac); } }
                    ui.label(RichText::new(if c.nom.is_empty() { &c.mac } else { &c.ip }).small().weak());
                });
            });
            let nom = e.groupe.nom.trim();
            let pris = self.groupes.iter().enumerate().any(|(n, g)| Some(n) != e.place && g.nom.to_lowercase() == nom.to_lowercase());
            ui.horizontal(|ui| {
                ok = ui.add_enabled(!nom.is_empty() && !pris && !e.groupe.macs.is_empty(), principal(tr("Enregistrer", "Save"))).on_disabled_hover_text(if pris { tr("Ce nom est déjà pris", "This name is already taken") } else { tr("Il faut un nom et au moins un appareil", "A name and at least one device are needed") }).clicked();
                fin = ui.button(tr("Annuler", "Cancel")).clicked();
            });
        });
        if ok {
            e.groupe.nom = e.groupe.nom.trim().into();
            match e.place.filter(|n| *n < self.groupes.len()) { Some(n) => self.groupes[n] = e.groupe, None => self.groupes.push(e.groupe) }
            self.ecrire_groupes();
        } else if !fin && !m.should_close() { self.groupe = Some(e); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qui_est_coupe() {
        let c = |mac: &str, ip: &str, bloque| Client { nom: mac.into(), mac: mac.into(), ip: ip.into(), bloque, ..Default::default() };
        let l = [c("A", "10.0.0.2", false), c("B", "10.0.0.3", true), c("C", "10.0.0.4", false), c("D", "10.0.0.5", false)];
        let g = Groupe { nom: "g".into(), macs: ["A", "B", "C", "Z"].map(String::from).to_vec() };
        let noms = |b| commandes(&g, &l, b, &["10.0.0.4".into()]).into_iter().map(|x| x.0).collect::<Vec<_>>();
        // B l'est déjà, C est ce PC, D n'est pas du groupe, Z est inconnu de la box.
        assert_eq!((noms(true), noms(false)), (vec!["A".to_string()], vec!["B".to_string()]));
        // Le réveil vaut pour tout le groupe, sauf ce PC.
        assert_eq!(reveils(&g, &l, &["10.0.0.4".into()]).into_iter().map(|x| x.0).collect::<Vec<_>>(), ["A", "B"]);
    }
    #[test]
    fn adresses_a_reserver() {
        let c = |mac: &str, ip: &str, actif| Client { mac: mac.into(), ip: ip.into(), actif, ..Default::default() };
        let l = [c("A", "192.168.1.2", true), c("B", "192.168.1.3", false), c("C", "192.168.1.4", true), c("D", "192.168.1.5", true), c("E", "", true), c("F", "192.168.1.7", true)];
        let g = Groupe { nom: "g".into(), macs: ["A", "B", "C", "D", "E"].map(String::from).to_vec() };
        let r = |mac: &str, ip: &str| Reservation { mac: mac.into(), ip: ip.into() };
        // B est hors ligne, C a déjà la sienne, l'adresse de D est promise à un autre, E n'en a pas, F n'est pas du groupe.
        let v = a_reserver(&g, &l, &[r("C", "192.168.1.40"), r("X", "192.168.1.5")], "192.168.1.1");
        assert_eq!(v.into_iter().map(|x| x.0).collect::<Vec<_>>(), ["A 192.168.1.2"]);
    }
    #[test]
    fn fin_d_une_coupure() {
        let c = |mac: &str, bloque| Client { mac: mac.into(), bloque, ..Default::default() };
        let l = [c("A", true), c("B", false), c("C", true)];
        let r = Retour { box_: "b".into(), macs: vec!["A".into(), "B".into()], fin: 100, ..Default::default() };
        assert_eq!(r.suite(Some(&l), 99), Suite::Attendre);
        // Box pas connectée : on attend, sans rien oublier.
        assert_eq!(r.suite(None, 500), Suite::Attendre);
        // C a été coupé à part : il le reste. B a déjà Internet.
        assert_eq!(r.suite(Some(&l), 100), Suite::Rendre(vec!["A".into()]));
        let apres = Retour { suite: 160, essais: 1, ..r.clone() };
        assert_eq!((apres.suite(Some(&l), 130), apres.suite(Some(&l[1..]), 160)), (Suite::Attendre, Suite::Fini));
        assert_eq!(Retour { essais: 5, ..r }.suite(Some(&l), 100), Suite::Abandon);
    }
}
