use curl::easy::{Easy,List,SslOpt};
use std::io::Write;
// req URL METHOD BODY [HEADER...]; prints "ok\nstatus\nheaderlen\n" + headers + body, or "err\n" + text
fn main(){ let a:Vec<String>=std::env::args().skip(1).collect(); let mut e=Easy::new();
 if a[0]=="version" { println!("{:?} {:?}",curl::Version::get().version(),curl::Version::get().ssl_version()); return }
 let mut body=vec![]; let mut done=false; let mut heads:Vec<u8>=vec![];
 let r=(||->Result<(),curl::Error>{ e.url(&a[0])?; e.follow_location(true)?; e.ssl_options(SslOpt::new().native_ca(true))?;
  if a[1]!="GET"{e.custom_request(&a[1])?;} if !a[2].is_empty(){e.post_fields_copy(a[2].as_bytes())?;}
  if a.len()>3{let mut l=List::new(); for h in &a[3..]{l.append(h)?;} e.http_headers(l)?;}
  let mut t=e.transfer(); t.write_function(|d|{body.extend_from_slice(d);Ok(d.len())})?; t.header_function(|d|{ if d.starts_with(b"HTTP/"){ let interim=heads.split(|b|*b==b' ').nth(1).is_none_or(|c|c.starts_with(b"1")); if interim {heads.clear();} else {done=true;} } if !done {heads.extend_from_slice(d);} true})?; t.perform() })();
 let mut o=std::io::stdout();
 match r { Ok(())=>{ 
  let mut hs:Vec<Vec<u8>>=vec![]; for l in heads.split_inclusive(|b|*b==b'\n'){ let t=l.trim_ascii_end(); if t.is_empty(){break;} if l[0]==b' '||l[0]==b'\t' { if let Some(p)=hs.last_mut(){p.push(b' ');p.extend_from_slice(t.trim_ascii_start());} } else {hs.push(t.to_vec());} }
  let hs=hs.join(&b'\n'); let hx=|b:&[u8]|b.iter().map(|x|format!("{x:02x}")).collect::<String>();
  write!(o,"ok\n{}\n{} {}",e.response_code().unwrap(),hx(&hs),hx(&body)).unwrap();}
  Err(x)=>{ write!(o,"err\n{}",x.extra_description().map(str::to_owned).unwrap_or_else(||x.description().to_owned())).unwrap() } } }
