//! Groupes d'appareils (« Consoles », « Enfants »…), pour couper ou rendre Internet à tous d'un coup. Gardés sur ce PC.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Groupe { pub nom: String, pub macs: Vec<String> }

/// Un répéteur emporterait tous ses appareils : il n'entre pas dans un groupe. Un décodeur TV, si.
fn membre(c: &Client) -> bool { matches!(c.role(), Role::Appareil | Role::Decodeur) }

/// Commandes pour tout un groupe : seulement les appareils connus de la box et pas déjà dans l'état voulu. Ni ce PC, ni un routeur.
fn commandes(g: &Groupe, l: &[Client], bloquer: bool, gardes: &[String]) -> Vec<(String, Action)> {
    l.iter().filter(|c| g.macs.contains(&c.mac) && c.bloque != bloquer && !(bloquer && (gardes.contains(&c.ip) || !membre(c))))
        .map(|c| (if c.nom.is_empty() { c.mac.clone() } else { c.nom.clone() }, Action::Bloquer(c.mac.clone(), bloquer))).collect()
}

/// Fenêtre d'un groupe : sa place dans la liste (None : nouveau), sa copie en cours de modification, et la recherche.
pub struct Edition { place: Option<usize>, groupe: Groupe, filtre: String }

impl App {
    fn ecrire_groupes(&self) { if let Err(x) = ecrire("groupes.json", &self.groupes) { noter(Niveau::Erreur, "App", f!("Groupes non enregistrés : {x}" => "Groups not saved: {x}")); } }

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
        ui.label(RichText::new(tr("Range tes appareils par groupe, pour couper Internet à tous d'un coup.", "Sort your devices into groups, to cut the Internet for all of them at once.")).weak());
        ui.add_space(4.0);
        let Some(i) = self.boite_n() else { ui.label(tr("Ajoute d'abord un routeur.", "Add a router first.")); return };
        let (k, libre, box_) = (self.fiches[i].capacites(), self.fiches[i].libre(), self.fiches[i].c.nom.clone());
        let peut = k.blocage && !k.filtre;
        if !peut { carte(ui, |ui| ui.label(RichText::new(f!("{box_} ne permet pas de couper Internet depuis l'app. Les groupes servent alors à ranger et à exporter." => "{box_} does not let the app cut the Internet. Groups are then only for sorting and exporting.")).color(orange()))); }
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
        let (mut demande, mut editer, mut supprimer) = (None, None, None);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| for (n, g) in self.groupes.iter().enumerate() {
            let membres: Vec<&Client> = tous.iter().filter(|c| g.macs.contains(&c.mac)).collect();
            let (couper, rendre) = (commandes(g, &l, true, &gardes), commandes(g, &l, false, &gardes));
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
                        ui.label(RichText::new(t).small().weak());
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        menu(ui, icone(ic::PLUS, 14.0), |ui| {
                            if ui.button(tr("Modifier…", "Edit…")).clicked() { editer = Some(n); ui.close(); }
                            if ui.button(RichText::new(tr("Supprimer le groupe", "Delete the group")).color(rouge())).on_hover_text(tr("Les appareils ne changent pas.", "The devices do not change.")).clicked() { supprimer = Some(n); ui.close(); }
                        });
                        if peut {
                            if !rendre.is_empty() && action(ui, libre, tr("Rendre Internet…", "Give Internet back…")).clicked() { demande = Some((n, false, rendre.clone())); }
                            if !couper.is_empty() && action(ui, libre, RichText::new(tr("Couper Internet…", "Cut the Internet…")).color(rouge())).clicked() { demande = Some((n, true, couper.clone())); }
                        }
                    });
                });
                ui.horizontal_wrapped(|ui| for c in &membres {
                    point(ui, if c.bloque { rouge() } else if c.actif { vert() } else { encre(160) });
                    ui.label(if c.nom.is_empty() { &c.mac } else { &c.nom });
                    ui.add_space(8.0);
                });
            }));
        });
        if let Some((n, bloquer, l)) = demande {
            let (noms, mut actions): (Vec<String>, Vec<Action>) = l.into_iter().unzip();
            let (nom, liste) = (&self.groupes[n].nom, noms.join(", "));
            let t = if bloquer { f!("Couper Internet à « {nom} » ({} appareils : {liste}) ? Ils restent joignables dans la maison." => "Cut the Internet for \"{nom}\" ({} devices: {liste})? They can still be reached at home.", noms.len()) }
                else { f!("Rendre Internet à « {nom} » ({} appareils : {liste}) ?" => "Give the Internet back to \"{nom}\" ({} devices: {liste})?", noms.len()) };
            let premiere = actions.remove(0);
            self.demander(premiere, t);
            if let Some(d) = &mut self.demande { d.fiche = i; d.suite = actions; }
        }
        if let Some(n) = editer { self.groupe = Some(Edition { place: Some(n), groupe: self.groupes[n].clone(), filtre: String::new() }); }
        if let Some(n) = supprimer { self.groupes.remove(n); self.ecrire_groupes(); }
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
    }
}
