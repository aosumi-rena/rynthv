pub const NAMES:[&str;26]=["Staccato","Tenuto","Accent","Slur","Portamento","Tremolo","Breath","Harmonics","Scoop","Doit","Fall","Open","Stopped","Straight","Cup","Stem","Senza Sordino","Con Sordino","Arco","C. Legno","Pizz.","Bridge","Center","Fingerb.","Trill Major","Trill Minor"];

pub fn validate(names:&[String])->Result<(),String> {
    for name in names {
        if !NAMES.contains(&name.as_str()) {return Err(format!("Unknown instrument articulation: {name}"));}
    }
    Ok(())
}

pub fn needs_technique_auxiliary(name:&str)->bool {
    !matches!(name,"Slur"|"Accent"|"Staccato"|"Tenuto"|"Trill Minor"|"Trill Major"|"Tremolo"|"Fall"|"Breath"|"Harmonics")
}
