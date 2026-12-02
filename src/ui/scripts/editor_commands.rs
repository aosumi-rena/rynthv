use crate::app::App;
use serde_json::{Value,json};
use std::collections::BTreeMap;

pub(super) fn request(app:&mut App,args:&[Value])->Result<Value,String> {
    let method=args.first().and_then(Value::as_str).ok_or("Missing editor command")?;
    let values=args.get(1).and_then(Value::as_array).ok_or("Missing editor operands")?;
    if app.editor.is_editing()||app.gesture.is_some()||app.group_gesture.is_some(){return Err("The editor has unfinished edits".into());}
    let id=|i:usize|values.get(i).and_then(rynthv::scripting::snapshot::read_id).ok_or("Invalid editor object identity");
    let changed=match method {
        "track"=>{
            let track=id(0)?;if !app.editor.project.tracks.iter().any(|t|t.id==track){return Err("Track is not in the current project".into());}
            app.editor.select_track(track);true
        },
        "group"=>{
            let (track,reference)=(id(0)?,id(1)?);
            if !app.editor.project.tracks.iter().any(|t|t.id==track&&!t.is_instrumental()&&t.visible_references().any(|r|r.id==reference)) {
                return Err("Group reference is not in the current project".into());
            }
            app.editor.select_reference(track,reference);true
        },
        "articulations"=>{
            let names=crate::ui::instruments::current(app).map(|e|e.articulations.clone()).unwrap_or_default();
            return Ok(json!({"value":names}));
        },
        "articulation"|"smart"|"clear"=>{
            if !app.editor.current_track().is_instrument(){return Err("An instrument track is required".into());}
            let name=if method=="articulation" {
                let name=values.first().and_then(Value::as_str).ok_or("Missing articulation name")?;
                if !crate::ui::instruments::current(app).is_some_and(|e|e.articulations.iter().any(|v|v==name)) {
                    return Err(format!("This instrument does not support {name}"));
                }
                if crate::synthesis::instruments::articulation::needs_technique_auxiliary(name) {
                    return Err(format!("A compatible instrument auxiliary is required for {name}"));
                }
                Some(name.to_owned())
            }else{None};
            let enabled=values.get(usize::from(method=="articulation")).and_then(Value::as_bool).unwrap_or(false);
            let reference=app.editor.reference.ok_or("No active note group")?;
            let selected=app.editor.selected.clone();
            if selected.is_empty(){return Ok(json!({"value":null}));}
            let prepared=app.synthesis.instruments.outputs.get(&reference).map(|o|o.controls.clone()).unwrap_or_default();
            if method=="smart"&&!enabled&&app.editor.notes().iter().any(|n|selected.contains(&n.id)
                &&n.attributes.get("articulationsFixed").and_then(Value::as_bool)==Some(false)&&!prepared.contains_key(&n.id)) {
                return Err("Automatic instrument controls are still being prepared".into());
            }
            let current:BTreeMap<_,_>=app.editor.notes().iter().filter(|n|selected.contains(&n.id)).map(|n|
                (n.id,crate::ui::instruments::effective_articulations(app,reference,n))).collect();
            let connected=app.editor.notes().windows(2).filter(|v|v[0].onset+v[0].duration==v[1].onset)
                .map(|v|v[0].id).collect::<std::collections::BTreeSet<_>>();
            app.editor.begin("Articulation");
            if let Some(group)=app.editor.group_mut(){for note in &mut group.notes {
                if !selected.contains(&note.id){continue;}
                let mut names=current.get(&note.id).cloned().unwrap_or_default();
                match method {
                    "clear"=>names.clear(),
                    "smart" if enabled=>{note.attributes.remove("articulations");note.attributes.remove("dynamic");},
                    "smart"=>{if let Some(value)=prepared.get(&note.id){note.attributes.entry("dynamic".into()).or_insert(json!(value.dynamic));}},
                    "articulation"=>{
                        let name=name.as_deref().unwrap();
                        if name=="Slur"&&!connected.contains(&note.id){continue;}
                        names.retain(|v|v!=name);
                        if enabled {
                            if name.starts_with("Trill "){names.retain(|v|!matches!(v.as_str(),"Staccato"|"Tremolo"|"Trill Major"|"Trill Minor"));}
                            if matches!(name,"Staccato"|"Tremolo")&&names.iter().any(|v|v.starts_with("Trill ")){continue;}
                            if name=="Fall"&&!names.iter().any(|v|v=="Accent"){names.push("Accent".into());}
                            names.push(name.into());
                        }
                    },
                    _=>{},
                }
                if method!="smart"||!enabled{note.attributes.insert("articulations".into(),json!(names));}
                note.attributes.insert("articulationsFixed".into(),json!(!(method=="smart"&&enabled)));
            }}
            app.editor.finish();true
        },
        _=>return Err(format!("Unknown editor command: {method}")),
    };
    Ok(if changed{json!({"value":null,"context":super::context::snapshot(app)?})}else{json!({"value":null})})
}
