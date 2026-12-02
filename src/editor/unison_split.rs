use super::Editor;
use crate::{
    model::{EntityId, Group, GroupRef, new_id},
    synthesis::unison::UnisonSettings,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

impl Editor {
    fn unison_split_targets(&self) -> Vec<&GroupRef> {
        let track = self.current_track();
        if track.is_instrumental() || track.is_instrument() { return Vec::new(); }
        if self.group_focus && !self.selected_groups.is_empty() {
            track.references().filter(|r| self.selected_groups.contains(&(track.id, r.id))).collect()
        } else if self.track_focus {
            track.visible_references().collect()
        } else {
            vec![self.active_ref().unwrap_or(&track.main_ref)]
        }
    }

    pub fn unison_split_count(&self) -> Result<usize, String> {
        self.unison_split_targets().into_iter().map(|r|
            UnisonSettings::from_voice(r.extra.get("voice")).map(|s| s.count).map_err(|e|e.to_string())
        ).try_fold(1, |a, b| b.map(|b|a.max(b)))
    }

    pub fn split_unison_tracks(&mut self, per_track: usize, unload: bool) -> Result<usize, String> {
        if self.is_editing() { return Err("请先完成当前编辑".into()); }
        let targets = self.unison_split_targets();
        let maximum = self.unison_split_count()?;
        if per_track == 0 || per_track >= maximum || maximum > 16 {
            return Err("齐唱参数超出范围".into());
        }
        let source = self.current_track().clone();
        let mut selected = Vec::new();
        let mut groups = BTreeMap::new();
        for reference in targets {
            let settings = UnisonSettings::from_voice(reference.extra.get("voice")).map_err(|e|e.to_string())?;
            if settings.count <= per_track { continue; }
            if !groups.contains_key(&reference.group_id) {
                let mut group = self.project.group(&reference.group_id)
                    .ok_or("选中的音符组已经改变")?.clone();
                super::tracks::renew_group(&mut group);
                groups.insert(reference.group_id.clone(), group);
            }
            selected.push((reference.clone(), settings));
        }
        let count = maximum.div_ceil(per_track);
        let mut tracks = Vec::with_capacity(count);
        for index in 0..count {
            let members = per_track.min(maximum - index * per_track);
            let mut track = source.clone();
            track.id = new_id();
            track.name = format!("{} #{}", source.name, index + 1);
            track.main_group = Group::new(&source.main_group.name);
            track.main_ref.renew_identity();
            track.main_ref.group_id = track.main_group.uuid.clone();
            track.groups.clear();
            let gain = source.mixer.get("gainDecibel").and_then(|v|v.as_f64()).unwrap_or(0.);
            track.mixer.insert("gainDecibel".into(), json!(gain + 10. * (members as f64 / maximum as f64).log10()));
            if unload { unload_voice(&mut track.main_ref); }
            tracks.push(track);
        }
        for (original, settings) in &selected {
            let group = &groups[&original.group_id];
            for (index, track) in tracks.iter_mut().enumerate() {
                let first = index * per_track;
                if first >= settings.count { break; }
                let members = per_track.min(settings.count - first);
                let mut reference = original.clone();
                reference.renew_identity();
                reference.group_id = group.uuid.clone();
                if unload {
                    unload_voice(&mut reference);
                } else {
                    let voice = reference.extra.entry("voice".into()).or_insert_with(||json!({}))
                        .as_object_mut().ok_or("voice 字段必须是对象")?;
                    voice.insert("choirNumStems".into(), json!(members));
                    voice.insert("choirSeatingFullSize".into(), json!(settings.count));
                    voice.insert("choirSeatingCenterIndex".into(), json!(first + (members + 1) / 2));
                }
                track.groups.push(reference);
            }
        }
        let ids: BTreeSet<EntityId> = selected.iter().map(|(r,_)|r.id).collect();
        let source_index = self.project.tracks.iter().position(|t|t.id == source.id).ok_or("选中的音符组已经改变")?;
        self.begin("Split Unison into Tracks");
        let source_track = &mut self.project.tracks[source_index];
        for reference in std::iter::once(&mut source_track.main_ref)
            .chain(source_track.groups.iter_mut()) {
            if ids.contains(&reference.id) { reference.mute = true; }
        }
        self.project.library.extend(groups.into_values());
        self.selected_tracks = tracks.iter().map(|t|t.id).collect();
        self.track = tracks[0].id;
        self.project.tracks.splice(source_index + 1..source_index + 1, tracks);
        self.reference = None;
        self.selected.clear();
        self.selected_groups.clear();
        self.group_focus = false;
        self.track_focus = true;
        self.track_anchor = self.track;
        self.update_track_order();
        self.finish();
        Ok(count)
    }
}

fn unload_voice(reference: &mut GroupRef) {
    reference.database = json!({"name":"", "version":"-2", "backendType":""});
    reference.extra.remove("voice");
    reference.extra.remove("voicePresetName");
}
