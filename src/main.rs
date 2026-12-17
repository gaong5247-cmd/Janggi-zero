// SPDX-License-Identifier: GPL-3.0-or-later
use janggi_zero::{search, Evaluator, Position, Query, Result, SearchRequest, Worker};
use std::{io::{self, BufRead, Write}, sync::{Arc, atomic::{AtomicU64, Ordering}, mpsc}, time::{Duration, Instant}};
#[derive(Clone, Copy, PartialEq, Eq)] enum Protocol { Uci, Ucci, Usi, Cyclone, Xboard }
fn decode(m:&str,p:Protocol)->Result<String>{
    if p==Protocol::Uci {
        let b=m.as_bytes(); if !(4..=6).contains(&b.len()) || !b.is_ascii(){return Err("invalid coordinate".into());}
        let split=b[1..].iter().position(|x|x.is_ascii_lowercase()).map(|i|i+1).ok_or("invalid coordinate")?;
        for s in [&m[..split],&m[split..]] {
            let f=s.as_bytes()[0]; let r=s[1..].parse::<u8>().map_err(|_|"invalid rank")?;
            if !(b'a'..=b'i').contains(&f)||!(1..=10).contains(&r){return Err("invalid square".into());}
        } return Ok(m.into());
    }
    let b=m.as_bytes(); if b.len()!=4 || !b.is_ascii(){return Err("expected four-character coordinate".into());}
    let sq=|a:u8,b:u8|->Result<String>{
        if p==Protocol::Usi {
            if !(b'1'..=b'9').contains(&a)||!(b'a'..=b'j').contains(&b){return Err("invalid USI square".into());}
            Ok(format!("{}{}",(b'a'+b'9'-a) as char,10-(b-b'a')))
        } else {
            if !(b'a'..=b'i').contains(&a)||!b.is_ascii_digit(){return Err("invalid square".into());}
            Ok(format!("{}{}",a as char,b-b'0'+1))
        }
    }; Ok(format!("{}{}",sq(b[0],b[1])?,sq(b[2],b[3])?))
}
fn encode(m:&str,p:Protocol)->String {
    if p==Protocol::Uci{return m.into();}
    let split=m.as_bytes()[1..].iter().position(|x|x.is_ascii_lowercase()).unwrap()+1;
    let sq=|s:&str|{
        let f=s.as_bytes()[0];let r=s[1..].parse::<u8>().unwrap();
        if p==Protocol::Usi {format!("{}{}",9-(f-b'a'),(b'a'+10-r) as char)}else{format!("{}{}",f as char,r-1)}
    };
    if p==Protocol::Xboard && m[..split]==m[split..]{return "@@@@".into();}
    format!("{}{}",sq(&m[..split]),sq(&m[split..]))
}
fn get_pass(pos:&Position,w:&mut Worker)->Result<String>{
    let result=w.evaluate(&[Query{pos:pos.clone(),noise:false,seed:0}])?;
    result.first().ok_or("no worker response")?.legal.iter().find(|m|{
        let i=m.as_bytes()[1..].iter().position(|x|x.is_ascii_lowercase()).unwrap()+1;
        m[..i]==m[i..]
    }).cloned().ok_or("pass not legal".into())
}
fn position(parts:&[&str],p:Protocol)->Result<Position>{
    let mut pos=Position::default();
    let i=match parts.first().copied(){
        Some("startpos")=>1,
        Some("fen")=>{let end=parts.iter().position(|x|*x=="moves").unwrap_or(parts.len());if end!=7{return Err("expected six FEN fields".into());}pos.fen=parts[1..end].join(" ");end},
        _=>return Err("expected startpos or fen".into())
    };
    let mut tail=&parts[i..]; if tail.first()==Some(&"moves"){tail=&tail[1..];}
    for m in tail {pos.moves.push(decode(m,p)?);}
    Ok(pos)
}
fn rpc(worker:&mut Worker)->Result<()>{
    for l in io::stdin().lock().lines(){
        let l=l.map_err(|e|e.to_string())?;
        let out=match serde_json::from_str::<SearchRequest>(&l).map_err(|e|e.to_string()).and_then(|req|search(worker,req,||false)){
            Ok(reports)=>serde_json::json!({"reports":reports}),Err(error)=>serde_json::json!({"error":error})
        };
        println!("{}",out);io::stdout().flush().map_err(|e|e.to_string())?;
    }Ok(())
}
fn main()->Result<()> {
    let mut w=Worker::start()?;
    if std::env::args().any(|a|a=="--rpc"){return rpc(&mut w);}
    let (tx,rx)=mpsc::channel(); let stopped=Arc::new(AtomicU64::new(0));let signal=stopped.clone();
    std::thread::spawn(move||{
        for (i,line) in io::stdin().lock().lines().enumerate(){
            let Ok(line)=line else{break}; let seq=i as u64+1;
            if matches!(line.trim(),"stop"|"quit"|"?"|"force"){signal.store(seq,Ordering::Relaxed);}
            if tx.send((seq,line)).is_err(){break;}
        }
        signal.store(u64::MAX,Ordering::Relaxed);
    });
    let mut p=Protocol::Uci; let mut pos=Position::default();let mut visits=128u64;let mut cpuct=1.6f32;
    let mut force=true; let mut x_ms=1000u64; let mut x_fixed=None;
    let mut banmoves:Vec<String>=vec![];
    for (seq,line) in rx {
        let words:Vec<_>=line.split_whitespace().collect(); if words.is_empty(){continue;}
        let cmd=words[0]; let args=&words[1..]; let mut go=false; let mut limit=visits;let mut time=None;
        let outcome:Result<()>= (||{
            match cmd {
                "quit"=>{},
                "uci"|"ucci"|"usi"=>{
                    p=match cmd{"ucci"=>Protocol::Ucci,"usi"=>Protocol::Usi,_=>if p==Protocol::Cyclone{p}else{Protocol::Uci}};
                    println!("id name Janggi Zero 0.1\nid author Janggi Zero contributors");
                    println!("option name Visits type spin default 128 min 2 max 1000000\noption name CPuct type string default 1.6\noption name UCI_Variant type combo default janggi var janggi");
                    println!("{}ok",cmd);
                },
                "ucicyclone"=>{p=Protocol::Cyclone;},
                "xboard"=>{p=Protocol::Xboard;force=true;},
                "protover"=>println!("feature myname=\"Janggi Zero 0.1\" variants=\"janggi\" setboard=1 usermove=1 ping=1 colors=0 analyze=0 sigint=0 sigterm=0 done=1"),
                "isready"=>println!("readyok"),
                "ucinewgame"|"usinewgame"|"newgame"|"new"=>{pos=Position::default();force=p!=Protocol::Xboard;banmoves.clear();},
                "position"=>{pos=position(args,p)?;banmoves.clear();},
                "setboard"=>{if args.len()!=6{return Err("expected FEN".into());}pos=Position{fen:args.join(" "),moves:vec![]};},
                "variant"=>{if args!=["janggi"]{return Err("only janggi is supported".into());}},
                "setoption"=>{
                    let (name,val)=if args.first()==Some(&"name"){
                        let i=args.iter().position(|x|*x=="value").ok_or("missing value")?;
                        (args[1..i].join(" "),args[i+1..].join(" "))
                    }else{(args.first().copied().unwrap_or("").into(),args.get(1..).unwrap_or(&[]).join(" "))};
                    match name.to_ascii_lowercase().as_str(){
                        "visits"=>visits=val.parse::<u64>().map_err(|_|"bad visits")?.clamp(2,1_000_000),
                        "cpuct"=>{let c=val.parse::<f32>().map_err(|_|"bad cpuct")?;if !c.is_finite()||c<=0.0{return Err("bad cpuct".into());}cpuct=c;},
                        "uci_variant"|"variant"=>if val!="janggi"{return Err("only janggi is supported".into());},
                        _=>{},
                    }
                },
                "banmoves"=>{banmoves=args.iter().map(|m|decode(m,p)).collect::<Result<Vec<_>>>()?;},
                "go"=>{
                    if p==Protocol::Xboard{force=false;go=true;time=Some(x_fixed.unwrap_or((x_ms/30).max(20)));limit=1_000_000;}
                    else {
                        go=true;
                        let num=|key:&str|args.windows(2).find(|x|x[0]==key).and_then(|x|x[1].parse::<u64>().ok());
                        if let Some(n)=num("nodes"){limit=n.clamp(1,1_000_000);}
                        else if let Some(d)=num("depth"){limit=d.saturating_mul(32).clamp(2,1_000_000);}
                        if let Some(t)=num("movetime"){time=Some(t.max(1));limit=1_000_000;}
                        else {
                            let white=(pos.fen.split_whitespace().nth(1)==Some("w")) ^ (pos.moves.len()%2==1);
                            let key=if white{"wtime"}else{"btime"};
                            if let Some(t)=num(key).or_else(||num("time")){time=Some((t/30).max(1));limit=1_000_000;}
                        }
                        if args.contains(&"infinite"){limit=1_000_000;time=None;}
                    }
                },
                "force"|"result"=>force=true,
                "ping"=>println!("pong {}",args.first().unwrap_or(&"0")),
                "time"=>if let Some(t)=args.first().and_then(|x|x.parse::<u64>().ok()){x_ms=t.saturating_mul(10);},
                "st"=>x_fixed=args.first().and_then(|x|x.parse::<f64>().ok()).filter(|x|x.is_finite()&&*x>0.0).map(|x|(x*1000.0) as u64),
                "undo"=>{pos.moves.pop();},
                "remove"=>{pos.moves.pop();pos.moves.pop();},
                "stop"|"?"|"otim"|"level"|"post"|"nopost"|"random"|"hard"|"easy"|"accepted"|"rejected"=>{},
                _ if p==Protocol::Xboard=>{
                    let m=if cmd=="usermove"{args.first().copied().ok_or("missing move")?}else{cmd};
                    let m=if m=="@@@@"{get_pass(&pos,&mut w)?}else{decode(m,p)?};
                    pos.moves.push(m);
                    if !force{go=true;time=Some(x_fixed.unwrap_or((x_ms/30).max(20)));limit=1_000_000;}
                },
                _=>{},
            }
            if go {
                let start=Instant::now();
                let mut reports=search(&mut w,SearchRequest{positions:vec![pos.clone()],visits:limit,noise:false,seed:0,cpuct},
                    || stopped.load(Ordering::Relaxed)>seq || time.map(|ms|start.elapsed()>=Duration::from_millis(ms)).unwrap_or(false))?;
                let r=reports.pop().ok_or("missing report")?;
                // UCCI banmoves are applied at selection; search still evaluates banned children.
                let best=r.policy.iter().find(|m|!banmoves.contains(&m.mv)).map(|m|m.mv.clone());
                if p==Protocol::Xboard {
                    if let Some(m)=best{println!("move {}",encode(&m,p));pos.moves.push(m);}
                    else if r.terminal{let white=(pos.fen.split_whitespace().nth(1)==Some("w")) ^ (pos.moves.len()%2==1);let result=if r.value.abs()<0.5{"1/2-1/2"}else if (r.value>0.0)==white{"1-0"}else{"0-1"};println!("{} {{terminal}}",result);force=true;}
                    else{println!("resign");}
                }else{
                    println!("info nodes {} score cp {}",r.visits,(r.value.clamp(-0.999,0.999).atanh()*400.0) as i32);
                    println!("bestmove {}",best.map(|m|encode(&m,p)).unwrap_or_else(||if p==Protocol::Usi{"resign".into()}else{"0000".into()}));
                }
            } Ok(())
        })();
        if let Err(e)=outcome{if p==Protocol::Xboard{println!("Error ({})",e);}else{println!("info string error: {}",e);if go{println!("bestmove 0000");}}}
        io::stdout().flush().map_err(|e|e.to_string())?;
        if cmd=="quit"{break;}
    } Ok(())
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn coordinates_round_trip(){for p in [Protocol::Uci,Protocol::Ucci,Protocol::Cyclone,Protocol::Usi,Protocol::Xboard]{let m="a10i1";assert_eq!(decode(&encode(m,p),p).unwrap(),m);}}
}
