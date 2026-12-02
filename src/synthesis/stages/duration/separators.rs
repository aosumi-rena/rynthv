use std::borrow::Cow;
use super::{DurationRecord,DurationResult,PhoneDuration,PhoneFeatures};
use crate::synthesis::voice::{PreparedTree,Result,VoiceError};

pub(super) fn filtered(records:&[DurationRecord])->Cow<'_,[DurationRecord]> {
    if !records.iter().flat_map(|r|&r.phones).any(|p|p.separator) {return Cow::Borrowed(records);}
    let mut out=records.to_vec();
    for record in &mut out {record.phones.retain(|p|!p.separator);}
    Cow::Owned(out)
}

pub(super) fn indices(records:&[DurationRecord])->Vec<usize> {
    records.iter().flat_map(|r|&r.phones).enumerate().filter_map(|(i,p)|(!p.separator).then_some(i)).collect()
}

pub(super) fn allocations(records:&[DurationRecord],values:Vec<PhoneDuration>)->Result<Vec<PhoneDuration>> {
    if !records.iter().flat_map(|r|&r.phones).any(|p|p.separator) {return Ok(values);}
    let mut values=values.into_iter();let mut out=Vec::new();
    for (record_index,record) in records.iter().enumerate() {
        for (phone_index,phone) in record.phones.iter().enumerate() {
            if phone.separator {out.push(PhoneDuration{record_index,phone_index,duration_seconds:0.0,frames:0});}
            else {
                let mut value=values.next().ok_or_else(||VoiceError::new("Missing DUR allocation before separator restoration"))?;
                if value.record_index!=record_index {return Err(VoiceError::new("DUR separator record correspondence changed"));}
                value.phone_index=phone_index;out.push(value);
            }
        }
    }
    if values.next().is_some(){return Err(VoiceError::new("Excess DUR allocations before separator restoration"));}
    Ok(out)
}

pub(super) fn restore(tree:&PreparedTree,records:&[DurationRecord],mut result:DurationResult)->Result<DurationResult> {
    if !records.iter().flat_map(|r|&r.phones).any(|p|p.separator) {return Ok(result);}
    let mut phones=result.prediction.phones.into_iter();
    let mut scalars=result.prediction.scalars.into_iter();
    let mut values=result.prediction.impulse_values.into_iter();
    let mut positions=result.prediction.impulse_positions.into_iter();
    let mut expanded=(Vec::new(),Vec::new(),Vec::new(),Vec::new());
    for (record_index,record) in records.iter().enumerate() {
        for phone in &record.phones {
            if phone.separator {
                let resolved=tree.resolve_phone_alphabet(&phone.language,&phone.token,phone.xsampa)?;
                expanded.0.push(PhoneFeatures {
                    unified_phone_index:resolved.unified_phone_index,language_index:resolved.language_index,
                    left_index:0,right_index:0,pitch:0.0,duration:0.0,record_index,
                    used_silence_fallback:resolved.used_silence_fallback,
                });
                expanded.1.push(0.0);expanded.2.push(0.0);expanded.3.push(0.0);
            } else {
                expanded.0.push(phones.next().ok_or_else(||VoiceError::new("Missing DUR phone before separator restoration"))?);
                expanded.1.push(scalars.next().ok_or_else(||VoiceError::new("Missing DUR scalar before separator restoration"))?);
                expanded.2.push(values.next().ok_or_else(||VoiceError::new("Missing DUR boundary before separator restoration"))?);
                expanded.3.push(positions.next().ok_or_else(||VoiceError::new("Missing DUR transition before separator restoration"))?);
            }
        }
    }
    result.durations=allocations(records,result.durations)?;
    result.natural_frames=result.durations.iter().map(|p|p.frames).collect();
    result.prediction.phones=expanded.0;result.prediction.scalars=expanded.1;
    result.prediction.impulse_values=expanded.2;result.prediction.impulse_positions=expanded.3;
    Ok(result)
}
