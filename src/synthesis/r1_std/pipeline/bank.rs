use super::{StdBankPaths,Result,ensure,StdError,reader::Reader,models::{Qsa,Kg},data::DataBank,language::Language};
use std::{collections::HashMap,sync::{Arc,Mutex}};
#[derive(Clone,Copy,Debug,PartialEq,Eq,Hash)]
pub(super) struct Address {pub entry:usize,pub syllable:usize,pub phone:usize,pub linked:bool}
#[derive(Clone)]
pub(super) struct Syllable {pub phones:Vec<usize>,pub start:Vec<f32>,pub end:Vec<f32>,pub onset_start:Vec<f32>,pub onset_end:Vec<f32>,pub blend:Vec<f32>,pub enabled:Vec<bool>,pub features:Option<Vec<Vec<f32>>>,pub encodings:Option<Vec<Vec<f32>>>}
pub(crate) struct StdBank {pub(super) paths:StdBankPaths,pub(super) entries:Vec<Vec<Syllable>>,linked_entries:Vec<Vec<LinkedSyllable>>,pub(super) phones:Vec<(String,String)>,
 pub(super) selectors:HashMap<String,usize>,pub(super) silence:usize,pub(super) qsa:Qsa,pub(super) kg:Option<Kg>,pub(super) rules:Vec<Rule>,pub(super) data:DataBank,pub(super) language:Language,pub(super) encoding_cache:Mutex<HashMap<[usize;3],Arc<super::models::Encoding>>>,pub(super) pools:Vec<Vec<Address>>}
struct LinkedSyllable {
    phones: Vec<usize>,
    targets: Vec<Address>,
}
pub(super) struct Rule {pub ops:[u16;6],pub arguments:[u16;6],pub replace:[u16;3],pub values:[f32;3]}
impl StdBank {
 pub fn output_rate(&self)->u32 {(self.data.config.nyquist*2.0) as u32}
 pub fn frame_seconds(&self)->f64{self.data.config.hop as f64}
 pub fn load(paths:StdBankPaths)->Result<Self>{
  let bytes=std::fs::read(&paths.metadata)?;ensure(bytes.len()<=128*1024*1024,"R1 metadata exceeds capacity")?;let mut r=Reader::new(&bytes);
  ensure(r.take(4)?==b"s5l "&&r.u32()?==3,"Unsupported R1 metadata format")?;r.take(24)?;
  let count=r.count(1_000_000)?;let contexts=r.count(1_000_000)?;
  let language=super::super::bank_language(&r.name()?,&r.name()?)
      .ok_or_else(||StdError::Unsupported("Unsupported R1 bank language or phone set".into()))?;
  let flags=r.take(4)?.to_vec();ensure(flags.iter().all(|b|*b<=1),"Invalid R1 metadata flags")?;
  ensure(flags[0]==0,"Unsupported stored R1 context encoding")?;
  let table=std::fs::read_to_string(crate::model::PhonemeCatalog::original_table(&paths.language_dir,language))?;
  let mut phones=Vec::new();let mut selectors=HashMap::new();
  for line in table.lines().filter(|line|!line.trim().is_empty()){let fields=line.trim_start_matches('\u{feff}').split_whitespace().collect::<Vec<_>>();ensure(fields.len()>=2&&!fields[0].is_empty(),"Invalid R1 ordered phone resource")?;
   ensure(selectors.insert(fields[0].to_owned(),phones.len()).is_none(),"Duplicate R1 phone resource identity")?;phones.push((fields[0].to_owned(),fields[1].to_owned()));}
  let silence=*selectors.get("sil").ok_or_else(||StdError::Invalid("R1 phone resource lacks sil".into()))?;
  let mut linked=Vec::new();let mut library=0;
  if flags[3]!=0{let n=r.count(64)?;let mut names=vec![r.name()?];for _ in 0..n{linked.push(r.count(1_000_000)?);names.push(r.name()?);}
   let data=paths.data.file_stem().and_then(|name|name.to_str());
   library=names.iter().position(|name|data.is_some_and(|data|data.eq_ignore_ascii_case(name))).ok_or_else(||StdError::Invalid("R1 data file is not a sub-library of this bank".into()))?;}
  r.take(32)?;let mut total=0usize;
  let mut entries=(0..count).map(|_|syllables(&mut r,phones.len(),&mut total,flags[0]!=0,flags[1]!=0)).collect::<Result<Vec<_>>>()?;
  let linked_entries=read_linked_entries(&mut r,contexts,&entries,phones.len(),&mut total)?;
  ensure(library==0 || linked_entries.is_empty(),"Linked R1 contexts require the default data sub-library")?;
  let mut selected=None;
  for(i,n)in linked.into_iter().enumerate(){let mut group=Vec::with_capacity(n);
   for _ in 0..n{let link=r.count(count)?;let mut entry=syllables(&mut r,phones.len(),&mut total,false,false)?;
    if i+1==library{let source=link.checked_sub(1).map(|at|&entries[at]).ok_or_else(||StdError::Invalid("R1 sub-library entry lacks its classifier link".into()))?;
     ensure(entry.len()==source.len()&&entry.iter().zip(source).all(|(a,b)|a.phones==b.phones),"R1 sub-library entry disagrees with its classifier link")?;
     for(syllable,from)in entry.iter_mut().zip(source){syllable.features=from.features.clone();syllable.encodings=from.encodings.clone();}
     group.push(entry);}}
   if i+1==library{selected=Some(group);}}
  if let Some(group)=selected{entries=group;}
  let qsa=Qsa::read(&r.blob()?)?;ensure(qsa.selectors==phones.len(),"R1 bank model and phone dictionary orders disagree")?;
  let kg=if flags[1]!=0{Some(Kg::read(&r.blob()?)?)}else{None};let mut rules=Vec::new();
  if flags[2]!=0{let n=r.count(65536)?;let patterns=r.take(n*24)?.to_vec();let mut p=Reader::new(&patterns);
   for _ in 0..n{let mut ops=[0;6];let mut arguments=[0;6];for v in &mut ops{*v=p.u16()?.min(12);}for v in &mut arguments{*v=p.u16()?;}
    let mut replace=[0;3];let mut values=[0.;3];for v in &mut replace{*v=r.u16()?;}for v in &mut values{*v=r.f32()?;}rules.push(Rule{ops,arguments,replace,values});}}
  ensure(r.at==bytes.len(),"Unconsumed R1 metadata bytes")?;
  let data=DataBank::load(&paths.data)?;ensure(data.units.len()==entries.len(),"R1 metadata/data entry mismatch")?;
  let language=Language::load(&paths.language_dir,language,&selectors)?;
  let mut pools=vec![Vec::new();phones.len()];
  for(e,entry)in entries.iter().enumerate(){for(s,syllable)in entry.iter().enumerate(){for p in 0..syllable.phones.len(){
   let prior=if p>0{syllable.enabled[p-1]}else if s>0{entry[s-1].enabled.last().copied().unwrap_or(false)}else{true};
   let next=if p+1<syllable.phones.len(){syllable.enabled[p+1]}else{entry.get(s+1).and_then(|s|s.enabled.first()).copied().unwrap_or(true)};
   if syllable.enabled[p]&&prior&&next{pools[syllable.phones[p]].push(Address{entry:e,syllable:s,phone:p,linked:false});}
  }}}
  for (entry,rows) in linked_entries.iter().enumerate() {
      for (syllable,row) in rows.iter().enumerate() {
          for (phone,&selector) in row.phones.iter().enumerate() {
              pools[selector].push(Address{entry,syllable,phone,linked:true});
          }
      }
  }
  Ok(Self{paths,entries,linked_entries,phones,selectors,silence,qsa,kg,rules,data,language,pools,encoding_cache:Mutex::new(HashMap::new())})
 }
 pub(super) fn syllable(&self,a:Address)->&Syllable{&self.entries[a.entry][a.syllable]}

 pub(super) fn physical(&self,a:Address)->Address {
     if a.linked {self.linked_entries[a.entry][a.syllable].targets[a.phone]} else {a}
 }
 fn logical_phones(&self,a:Address)->&[usize] {
     if a.linked {&self.linked_entries[a.entry][a.syllable].phones} else {&self.syllable(a).phones}
 }
 pub(super) fn phone(&self,a:Address)->usize{self.logical_phones(a)[a.phone]}
 pub(super) fn category(&self,p:usize)->&str{&self.phones[p].1}
 fn row_count(&self,a:Address)->usize {
     if a.linked {self.linked_entries[a.entry].len()} else {self.entries[a.entry].len()}
 }
 pub(super) fn has_forward(&self,a:Address)->bool {
     a.phone+1<self.logical_phones(a).len() || a.syllable+1<self.row_count(a)
 }
 pub(super) fn neighbor(&self,a:Address,forward:bool)->Option<Address> {
     let phones=self.logical_phones(a);
     if forward {
         if a.phone+1<phones.len() {return Some(Address{phone:a.phone+1,..a});}
         if a.syllable+1>=self.row_count(a) {return None;}
         let next=Address{syllable:a.syllable+1,phone:0,..a};
         return (!self.logical_phones(next).is_empty()).then_some(next);
     }
     if a.phone>0 {return Some(Address{phone:a.phone-1,..a});}
     let prev=Address{syllable:a.syllable.checked_sub(1)?,..a};
     Some(Address{phone:self.logical_phones(prev).len().checked_sub(1)?,..prev})
 }
 pub(super) fn backward_candidate(&self,a:Address)->Option<Address> {
     if a.linked && a.phone==0 && a.syllable>0 {
         let previous=Address{syllable:a.syllable-1,..a};
         if self.logical_phones(previous).is_empty() {
             return Some(Address{phone:usize::MAX,..previous});
         }
     }
     self.neighbor(a,false)
 }
 pub(super) fn context(&self,a:Address)->[usize;3] {
     if a.phone==usize::MAX {
         let next=Address{syllable:a.syllable+1,phone:0,..a};
         return [self.silence,self.silence,self.phone(next)];
     }
     [self.neighbor(a,false).map(|p|self.phone(p)).unwrap_or(self.silence),self.phone(a),
      self.neighbor(a,true).map(|p|self.phone(p)).unwrap_or(self.silence)]
 }
}

fn read_linked_entries(reader:&mut Reader, count:usize, entries:&[Vec<Syllable>],
    phone_count:usize, total:&mut usize)->Result<Vec<Vec<LinkedSyllable>>> {
    let mut contexts=Vec::new();
    for _ in 0..count {
        let row_count=reader.count(65536)?;
        let mut rows=Vec::new();
        for _ in 0..row_count {
            let n=reader.count(500)?;
            *total+=n;
            ensure(*total<=16_777_216,"R1 metadata phone capacity exceeded")?;
            let phones=reader.words(n)?.into_iter().map(usize::from).collect::<Vec<_>>();
            ensure(phones.iter().all(|&p|p<phone_count),"R1 linked phone outside dictionary")?;
            let entry_refs=reader.words(n)?;
            let syllable_refs=reader.words(n)?;
            let phone_refs=reader.words(n)?;
            let mut targets=Vec::with_capacity(n);
            for ((entry,syllable),phone) in entry_refs.into_iter().zip(syllable_refs).zip(phone_refs) {
                let invalid=||StdError::Invalid("Invalid R1 linked phone reference".into());
                let entry=usize::from(entry).checked_sub(1).ok_or_else(invalid)?;
                let syllable=usize::from(syllable).checked_sub(1).ok_or_else(invalid)?;
                let phone=usize::from(phone).checked_sub(1).ok_or_else(invalid)?;
                entries.get(entry).and_then(|e|e.get(syllable)).and_then(|s|s.phones.get(phone)).ok_or_else(invalid)?;
                targets.push(Address{entry,syllable,phone,linked:false});
            }
            rows.push(LinkedSyllable{phones,targets});
        }
        contexts.push(rows);
    }
    Ok(contexts)
}
fn syllables(r:&mut Reader,phones:usize,total:&mut usize,encodings:bool,features:bool)->Result<Vec<Syllable>>{
 let n=r.count(65536)?;let mut entry=Vec::with_capacity(n);for _ in 0..n {
  let n=r.count(500)?;*total+=n;ensure(*total<=16_777_216,"R1 metadata phone capacity exceeded")?;
  let ids=r.words(n)?.into_iter().map(usize::from).collect::<Vec<_>>();ensure(ids.iter().all(|i|*i<phones),"R1 stored phone outside dictionary")?;
  let(start,end,onset_start,onset_end,blend)=(r.floats(n)?,r.floats(n)?,r.floats(n)?,r.floats(n)?,r.floats(n)?);
  let enabled=r.take(n)?.iter().map(|b|*b!=0).collect();
  fn vectors(r:&mut Reader,n:usize)->Result<Vec<Vec<f32>>>{(0..n).map(|_|{let k=r.count(4096)?;r.floats(k)}).collect()}
  let encodings=if encodings{Some(vectors(r,n)?)}else{None};let features=if features{Some(vectors(r,n)?)}else{None};
  entry.push(Syllable{phones:ids,start,end,onset_start,onset_end,blend,enabled,features,encodings});}Ok(entry)
}
