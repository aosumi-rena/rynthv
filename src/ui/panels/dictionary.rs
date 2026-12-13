use super::controls::*;
use crate::ui::language_picker::{self,Choice};
use crate::{
    app::App,
    model::{Language, dictionary_name},
    ui::theme::*,
};
use eframe::egui::*;
mod advanced;
pub(crate) use advanced::show as advanced_reading;

#[derive(Clone)]
struct State {
    target: u64,
    dictionary: String,
    word: String,
    phones: String,
    xsampa: bool,
    new_name: String,
    new_target: Choice,
    language: Language,
    error: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            target: 0,
            dictionary: String::new(),
            word: String::new(),
            phones: String::new(),
            xsampa: false,
            new_name: String::new(),
            new_target: Choice::Inherit,
            language: Language::Mandarin,
            error: None,
        }
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, viewport_height: f32) {
    let track = app.editor.current_track();
    let reference = app.editor.active_ref().unwrap_or(&track.main_ref);
    let model = crate::model::reference_advanced_language(track,reference).map(str::to_owned);
    let native = crate::ui::phoneme_candidates::inherited_language(app);
    let resource = model.as_deref().and_then(|id| app.synthesis.library.dictionary_model(id)).cloned();
    let matching_dictionary = model.is_none() || resource.as_ref().is_some_and(|r|
        app.editor.project.dictionaries.values().any(|d| r.matches_dictionary(d)));
    let selection_matches = app.editor.selected.is_empty() || app.editor.notes().iter()
        .filter(|note|app.editor.selected.contains(&note.id))
        .filter_map(|note|app.editor.project.note_advanced_language(track,reference,note))
        .all(|id| Some(id)==model.as_deref() || resource.as_ref().is_some_and(|r|
            app.synthesis.library.dictionary_model(id).is_some_and(|m|m.variety==r.variety)));
    let enabled = matching_dictionary && selection_matches;
    let scope = (app.editor.instance,reference.id,model.as_deref(),native,enabled);
    ui.push_id(scope,|ui|ui.add_enabled_ui(enabled, |ui| ordinary(app, ui, viewport_height, model.as_deref(), resource.as_ref(), native)));
}

fn new_target(app:&App,ui:&mut Ui,state:&mut State,model:Option<&str>)->Option<(Language,Option<String>)> {
    let config = app.voice_inventory().and_then(|voice|voice.configuration.as_ref());
    let languages = config.map_or_else(||Language::ALL.to_vec(), |c|
        c.supported_languages.iter().filter_map(|s|Language::parse(s)).collect());
    let inherited = model.map(|id|Choice::Model(id.into())).unwrap_or_else(||
        Choice::Native(crate::ui::phoneme_candidates::inherited_language(app).unwrap_or(state.language).id().into()));
    language_picker::show(ui,app,"dictionary-target",&mut state.new_target,false,
        &crate::lformat!("{} (默认)", inherited.label(app,"")),true,config.map(|c|c.family),&languages);
    let target = match &state.new_target { Choice::Inherit=>&inherited, selected=>selected };
    match target {
        Choice::Native(id) => Language::parse(id).filter(|l|languages.contains(l)).map(|lang|(lang,None)),
        Choice::Model(id) => {
            let model = app.synthesis.library.dictionary_model(id)?;
            let family = config?.family;
            if !model.supports(family,&languages) { return None; }
            let donors:Vec<_> = languages.iter().copied()
                .map(|l|(l,crate::i18n::t(l.label()))).collect();
            if !donors.iter().any(|(l,_)|*l==state.language) { state.language = donors.first()?.0; }
            ui.weak(crate::i18n::t("Phoneset"));
            combo(ui,"dictionary-phoneset",&mut state.language,&donors);
            Some((state.language,Some(model.variety.clone())))
        },
        Choice::Inherit => None,
    }
}

fn ordinary(app:&mut App,ui:&mut Ui,viewport_height:f32,model:Option<&str>,resource:Option<&crate::synthesis::advanced_dictionary::ResourceModel>,native:Option<Language>) {
    let content_top = ui.next_widget_position().y;
    let id = ui.make_persistent_id("dictionary-state");
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<State>(id).unwrap_or_default());
    let track = app.editor.current_track();
    let target = app.editor.active_ref().unwrap_or(&track.main_ref);
    let target_id = target.id;
    let original = target
        .extra
        .get("dictionary")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let active = ui.is_enabled();
    let applies = |d:&crate::model::PronunciationDictionary| active && match model {
        Some(_) => resource.is_some_and(|r| r.matches_dictionary(d)),
        None => d.target_model().is_none() && native.is_none_or(|lang|d.language == lang),
    };
    let matches = |name:&str| app.editor.project.dictionaries.get(name).is_some_and(applies);
    let name = dictionary_name(track, target);
    let mismatch = !name.is_empty() && !matches(name);
    let name = if matches(name) { name.to_owned() } else { String::new() };
    if state.target!=target_id && let Some(language)=crate::ui::phoneme_candidates::inherited_language(app) {
        state.language=language;
    }
    if state.target != target_id || state.dictionary != name {
        state.target = target_id;
        state.dictionary.clone_from(&name);
        state.word.clear();
        state.phones.clear();
        state.xsampa=false;
        state.error = None;
    }
    padded(ui, |ui| {
        ui.weak(crate::i18n::t("当前词典"));
        let mut selected = original.clone();
        ComboBox::from_id_salt("dictionary-select")
            .width(ui.available_width())
            .selected_text(if mismatch || !ui.is_enabled() {
                ""
            } else if original.is_empty() {
                crate::i18n::t("（继承音轨默认值）")
            } else {
                &original
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selected, String::new(), crate::i18n::t("（继承音轨默认值）"));
                for (name, dictionary) in &app.editor.project.dictionaries {
                    if !applies(dictionary) { continue; }
                    ui.selectable_value(&mut selected, name.clone(), name)
                        .on_hover_text(crate::i18n::t(dictionary.language.label()));
                }
            });
        if selected != original {
            app.commit_lyric();
            app.editor.select_dictionary(&selected);
        }
        pair(ui, |ui, width| {
            let create = ui.add_sized(vec2(width, 28.0), Button::new(crate::i18n::t("新建…")));
            Popup::from_toggle_button_response(&create)
                .width(240.0)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    ui.label(crate::i18n::t("新建发音词典"));
                    field(ui, &mut state.new_name);
                    let selection = new_target(app,ui,&mut state,model);
                    if ui.add_enabled(selection.is_some() && !state.new_name.trim().is_empty(),Button::new(crate::i18n::t("创建"))).clicked()
                        && let Some((alphabet,target)) = selection {
                        app.commit_lyric();
                        match app
                            .editor
                            .create_target_dictionary(&state.new_name, alphabet, target.as_deref())
                        {
                            Ok(()) => {
                                state.new_name.clear();
                                state.new_target=Choice::Inherit;
                                state.error = None;
                                ui.close();
                            }
                            Err(message) => state.error = Some(message),
                        }
                    }
                    if let Some(message) = &state.error {
                        error(ui, message);
                    }
                });
            if ui
                .add_enabled(
                    !name.is_empty(),
                    Button::new(crate::i18n::t("移除")).min_size(vec2(width, 28.0)),
                )
                .clicked()
            {
                app.commit_lyric();
                app.editor.remove_dictionary(&name);
            }
        });
    });
    ui.painter().hline(
        ui.available_rect_before_wrap().x_range(),
        ui.next_widget_position().y,
        Stroke::new(1.0, EDGE()),
    );
    padded(ui, |ui| {
        let language = app.editor.project.dictionaries.get(&name).map(|d|d.language);
        ui.add_enabled_ui(language.is_some(), |ui| {
            ui.weak(crate::i18n::t("字词"));
            field(ui, &mut state.word);
            ui.weak(crate::i18n::t("音素"));
            crate::ui::phoneme_text::field(ui,&mut state.phones,field);
            let enabled=ui.is_enabled() && crate::ui::phoneme_candidates::xsampa_enabled(app);
            let mut xsampa=enabled && state.xsampa;
            if ui.add_enabled(enabled,Checkbox::new(&mut xsampa,crate::i18n::t("Use X-SAMPA phonemes"))).changed()
                && let Some(language)=language
                && let Ok(catalog)=crate::ui::phoneme_candidates::catalog(app,ui.ctx()) {
                state.xsampa=xsampa;
                state.phones=state.phones.split_whitespace().map(|token|
                    catalog.convert(language,token,state.xsampa).unwrap_or_else(|_|token.to_owned()))
                    .collect::<Vec<_>>().join(" ");
            }
            pair(ui, |ui, width| {
                if ui
                    .add_enabled(
                        !state.word.trim().is_empty() && !state.phones.trim().is_empty(),
                        Button::new(crate::i18n::t("Set")).min_size(vec2(width, 28.0)),
                    )
                    .clicked()
                {
                    app.commit_lyric();
                    state.error = app
                        .editor
                        .set_dictionary_entry(&name, &state.word, Some(&state.phones),state.xsampa)
                        .err();
                }
                let exists = app.editor.project.dictionaries.get(&name)
                    .is_some_and(|dict| dict.entries.contains_key(state.word.trim()));
                if ui
                    .add_enabled(exists, Button::new(crate::i18n::t("移除")).min_size(vec2(width, 28.0)))
                    .clicked()
                {
                    app.commit_lyric();
                    state.error = app
                        .editor
                        .set_dictionary_entry(&name, &state.word, None,false)
                        .err();
                    state.word.clear();
                    state.phones.clear();
                }
            });
        });
        if let Some(message) = &state.error {
            error(ui, message);
        }

        let height =
            (viewport_height - (ui.next_widget_position().y - content_top) - 32.0).max(210.0);
        Frame::new()
            .fill(BACKGROUND())
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_min_height(height);
                ui.set_width(ui.available_width());
                let half = (ui.available_width() * 0.3).max(25.0);
                let phone_width=(ui.available_width()*0.42).max(25.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        vec2(half, 24.0),
                        Label::new(RichText::new(crate::i18n::t("字词")).color(MUTED())),
                    );
                    ui.add_sized(vec2(phone_width,24.0),Label::new(crate::i18n::t("发音")));
                    ui.weak(crate::i18n::t("Phoneset"));
                });
                ScrollArea::vertical()
                    .id_salt("dictionary-entries")
                    .max_height(height - 28.0)
                    .show(ui, |ui| {
                        if let Some(dictionary) = app.editor.project.dictionaries.get(&name) {
                            for (word, phones) in &dictionary.entries {
                                ui.horizontal(|ui| {
                                    if ui
                                        .add_sized(
                                            vec2(half, 26.0),
                                            Button::selectable(state.word == *word, word),
                                        )
                                        .clicked()
                                    {
                                        state.word.clone_from(word);
                                        state.phones.clone_from(phones);
                                        state.xsampa=dictionary.xsampa_entries.contains(word);
                                    }
                                    if ui.add_sized(vec2(phone_width,26.0),Label::new(crate::ui::phoneme_text::display(phones).as_ref()).sense(Sense::click())).clicked() {
                                        state.word.clone_from(word);
                                        state.phones.clone_from(phones);
                                        state.xsampa=dictionary.xsampa_entries.contains(word);
                                    }
                                    ui.weak(if dictionary.xsampa_entries.contains(word){"X-SAMPA"}else{""});
                                });
                            }
                        }
                    });
            });
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
}
