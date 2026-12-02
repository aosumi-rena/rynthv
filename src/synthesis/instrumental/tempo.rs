use crate::synthesis::audio::RenderedAudio;
use rustfft::{FftPlanner,num_complex::Complex32};
use serde::Serialize;
use std::{f32::consts::TAU,sync::atomic::{AtomicBool,Ordering}};

#[derive(Clone,Debug,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Analysis {pub bpm:f64,pub alternative_bpms:Vec<f64>,pub beat_locations:Vec<f64>}

pub fn analyze_file(path:&std::path::Path)->Result<Analysis,String> {
    let asset=super::load(path)?;
    analyze(&asset.audio,0.,asset.audio.duration_seconds(),&AtomicBool::new(false))
}
pub fn analyze_file_range(path:&std::path::Path,begin:f64,end:f64)->Result<Analysis,String> {
    let asset=super::load(path)?;
    analyze(&asset.audio,begin,end.min(asset.audio.duration_seconds()),&AtomicBool::new(false))
}

pub fn analyze(audio:&RenderedAudio,begin:f64,end:f64,cancel:&AtomicBool)->Result<Analysis,String> {
    if !begin.is_finite()||!end.is_finite()||begin<0.||end<=begin||end>audio.duration_seconds()+0.001 {
        return Err("Invalid audio analysis interval".into());
    }
    if end-begin<2. {return Err("The audio is too short to detect a stable tempo".into());}
    if end-begin>1800. {return Err("Tempo analysis is limited to 30 minutes per clip".into());}
    let rate=audio.sample_rate()as usize;
    let hop=(rate+100)/200;let width=((rate as f64*0.04)as usize).next_power_of_two();
    if hop==0||width<2{return Err("Unsupported audio analysis sample rate".into());}
    let start=(begin*rate as f64).round()as usize;let stop=((end*rate as f64).round()as usize).min(audio.frames());
    let channels=audio.layout().channels();let samples=audio.samples();
    let mono=|i:usize|samples[i*channels..(i+1)*channels].iter().sum::<f32>()/channels as f32;
    let rms=((start..stop).map(|i|{let x=mono(i);f64::from(x*x)}).sum::<f64>()/(stop-start)as f64).sqrt();
    if rms<1e-7{return Err("No rhythmic audio was found".into());}
    let gain=(0.1/(rms+0.005))as f32;
    let mut planner=FftPlanner::<f32>::new();let fft=planner.plan_fft_forward(width);
    let mut scratch=vec![Complex32::default();fft.get_inplace_scratch_len()];
    let mut frame=vec![Complex32::default();width];let mut prior=vec![0f32;width/2+1];
    let window=(0..width).map(|i|0.5-0.5*(TAU*i as f32/width as f32).cos()).collect::<Vec<_>>();
    let count=(stop-start).div_ceil(hop);let clock=rate as f64/hop as f64;let mut flux=Vec::with_capacity(count);
    for n in 0..count {
        if cancel.load(Ordering::Relaxed){return Err("Tempo analysis cancelled".into());}
        let center=start+n*hop;
        for (i,v)in frame.iter_mut().enumerate(){
            let at=center as isize+i as isize-width as isize/2;
            *v=Complex32::new(if at>=start as isize&&(at as usize)<stop{mono(at as usize)*gain*window[i]}else{0.},0.);
        }
        fft.process_with_scratch(&mut frame,&mut scratch);
        let mut value=0.;
        for (k,p)in prior.iter_mut().enumerate().skip(1){
            let magnitude=(1.+frame[k].norm()).ln();value+=(magnitude-*p).max(0.);*p=magnitude;
        }
        flux.push(f64::from(value));
    }
    let radius=(clock*0.075).round()as usize;let mut sum=vec![0.;flux.len()+1];
    for (i,v)in flux.iter().enumerate(){sum[i+1]=sum[i]+v;}
    let onset=flux.iter().enumerate().map(|(i,v)|{
        let a=i.saturating_sub(radius);let b=(i+radius+1).min(flux.len());(v-(sum[b]-sum[a])/(b-a)as f64).max(0.)
    }).collect::<Vec<_>>();
    let energy=onset.iter().map(|v|v*v).sum::<f64>();
    if energy<1e-12{return Err("No rhythmic audio was found".into());}
    let low=(60.*clock/200.).floor()as usize;let high=((60.*clock/60.).ceil()as usize).min(onset.len()/2);
    if high<=low{return Err("The audio is too short to detect a stable tempo".into());}
    let mut correlations=vec![0.;high+2];
    for lag in low.saturating_sub(1)..=high+1 {
        if cancel.load(Ordering::Relaxed){return Err("Tempo analysis cancelled".into());}
        correlations[lag]=onset[lag..].iter().zip(&onset).map(|(a,b)|a*b).sum::<f64>()/(onset.len()-lag)as f64;
    }
    let max=onset.iter().copied().fold(0.,f64::max);
    let peaks=onset.iter().enumerate().skip(1).take(onset.len()-2).filter(|(i,v)|
        **v>max*0.12&&**v>onset[i-1]&&**v>=onset[i+1]).map(|(i,v)|(i as f64,*v)).collect::<Vec<_>>();
    if peaks.len()<3{return Err("No stable tempo was found".into());}
    let mut phases=peaks.clone();phases.sort_by(|a,b|b.1.total_cmp(&a.1));phases.truncate(32);
    let mut candidates=Vec::new();
    for lag in low..=high {
        let y=correlations[lag];if y<=0.||y<correlations[lag-1]||y<=correlations[lag+1]{continue;}
        let curvature=correlations[lag-1]-2.*y+correlations[lag+1];
        let shift=if curvature.abs()>1e-12{(0.5*(correlations[lag-1]-correlations[lag+1])/curvature).clamp(-0.5,0.5)}else{0.};
        let period=lag as f64+shift;let mut best=(0.,0.);
        for &(phase,_)in &phases {
            let score=peaks.iter().map(|&(p,v)|{let d=((p-phase)/period).round()*period+phase-p;v*(-0.5*(d/(clock*0.025)).powi(2)).exp()}).sum::<f64>();
            if score>best.0{best=(score,phase);}
        }
        candidates.push((y*best.0,period,best.1));
    }
    candidates.sort_by(|a,b|b.0.total_cmp(&a.0));
    let &(_,mut period,phase)=candidates.first().ok_or("No stable tempo was found")?;
    let mut points=Vec::new();
    for &(p,v)in &peaks {
        let beat=((p-phase)/period).round();if (p-phase-beat*period).abs()<clock*0.04{points.push((beat,p,v));}
    }
    let total=points.iter().map(|p|p.2).sum::<f64>();
    let x=points.iter().map(|p|p.0*p.2).sum::<f64>()/total;let y=points.iter().map(|p|p.1*p.2).sum::<f64>()/total;
    let denom=points.iter().map(|p|(p.0-x).powi(2)*p.2).sum::<f64>();
    if denom>0.{period=points.iter().map(|p|(p.0-x)*(p.1-y)*p.2).sum::<f64>()/denom;}
    let bpm=60.*clock/period;if !(60.-0.01..=200.+0.01).contains(&bpm){return Err("No stable tempo was found".into());}
    let origin=(y-x*period).rem_euclid(period);let seconds=period/clock;
    let mut beat_locations=Vec::new();let mut t=begin+origin/clock;
    while t<end{beat_locations.push(t);t+=seconds;}
    let mut alternative_bpms=vec![bpm];
    for &(_,p,_)in &candidates {
        let b=60.*clock/p;
        if (60.0..=200.0).contains(&b)&&alternative_bpms.iter().all(|v|(v-b).abs()>1.){alternative_bpms.push(b);}
        if alternative_bpms.len()==3{break;}
    }
    Ok(Analysis{bpm,alternative_bpms,beat_locations})
}
