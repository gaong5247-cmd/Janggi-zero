// SPDX-License-Identifier: GPL-3.0-or-later
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

pub const START: &str = "rnba1abnr/4k4/1c5c1/p1p1p1p1p/9/9/P1P1P1P1P/1C5C1/4K4/RNBA1ABNR w - - 0 1";
pub type Result<T> = std::result::Result<T, String>;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Position { pub fen: String, #[serde(default)] pub moves: Vec<String> }
impl Default for Position {
    fn default() -> Self { Self { fen: START.into(), moves: vec![] } }
}
#[derive(Clone, Serialize)]
pub struct Query { #[serde(flatten)] pub pos: Position, pub noise: bool, pub seed: u64 }
#[derive(Debug, Deserialize)]
pub struct Evaluation { pub legal: Vec<String>, pub priors: Vec<f32>, pub value: f32, pub terminal: bool }
pub trait Evaluator { fn evaluate(&mut self, positions: &[Query]) -> Result<Vec<Evaluation>>; }
pub struct Worker { child: Child, input: ChildStdin, output: BufReader<ChildStdout> }
impl Worker {
    pub fn start() -> Result<Self> {
        let python = std::env::var("JZ_PYTHON").unwrap_or_else(|_| "python".into());
        let script = std::env::var("JZ_WORKER").unwrap_or_else(|_| "../janggi-trainer/worker.py".into());
        let mut child = Command::new(python).arg(script).stdin(Stdio::piped())
            .stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().map_err(|e| e.to_string())?;
        let input = child.stdin.take().ok_or("worker stdin missing")?;
        let output = BufReader::new(child.stdout.take().ok_or("worker stdout missing")?);
        Ok(Self { child, input, output })
    }
}
impl Evaluator for Worker {
    fn evaluate(&mut self, positions: &[Query]) -> Result<Vec<Evaluation>> {
        serde_json::to_writer(&mut self.input, &serde_json::json!({"positions":positions})).map_err(|e| e.to_string())?;
        self.input.write_all(b"\n").and_then(|_| self.input.flush()).map_err(|e| e.to_string())?;
        let mut line = String::new();
        if self.output.read_line(&mut line).map_err(|e| e.to_string())? == 0 { return Err("worker exited".into()); }
        let v: serde_json::Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(error) = v.get("error") { return Err(error.to_string()); }
        serde_json::from_value(v.get("evaluations").cloned().ok_or("worker missing evaluations")?).map_err(|e| e.to_string())
    }
}
impl Drop for Worker { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }

#[derive(Default)]
struct Node { visits: u64, sum: f64, expanded: bool, terminal: Option<f32>, edges: Vec<Edge> }
struct Edge { mv: String, prior: f32, child: Option<usize> }
struct Tree { nodes: Vec<Node>, pos: Position }
impl Tree {
    fn new(pos: Position) -> Self { Self { nodes: vec![Node::default()], pos } }
    fn leaf(&mut self, cpuct: f32) -> (Vec<usize>, Position) {
        let mut path = vec![0]; let mut pos = self.pos.clone();
        loop {
            let idx = *path.last().unwrap();
            let n = &self.nodes[idx];
            if !n.expanded || n.terminal.is_some() { return (path, pos); }
            let mut best = (f64::NEG_INFINITY, 0);
            for (i, e) in n.edges.iter().enumerate() {
                let (visits, q) = e.child.map(|c| {
                    let ch = &self.nodes[c];
                    (ch.visits, if ch.visits == 0 { 0.0 } else { -ch.sum / ch.visits as f64 })
                }).unwrap_or((0, 0.0));
                let u = cpuct as f64 * e.prior as f64 * (n.visits.max(1) as f64).sqrt() / (1 + visits) as f64;
                if q + u > best.0 { best = (q+u, i); }
            }
            let edge = best.1;
            pos.moves.push(self.nodes[idx].edges[edge].mv.clone());
            let child = match self.nodes[idx].edges[edge].child {
                Some(c) => c,
                None => { let c = self.nodes.len(); self.nodes.push(Node::default()); self.nodes[idx].edges[edge].child = Some(c); c }
            };
            path.push(child);
        }
    }
    fn expand(&mut self, idx: usize, result: Evaluation) -> Result<f32> {
        if !result.value.is_finite() || result.value.abs() > 1.00001 { return Err("invalid worker value".into()); }
        let n = &mut self.nodes[idx];
        n.expanded = true;
        if result.terminal {
            if !result.legal.is_empty() { return Err("terminal with legal actions".into()); }
            n.terminal = Some(result.value);
        } else {
            if result.legal.is_empty() || result.legal.len() != result.priors.len() { return Err("invalid legal/prior lengths".into()); }
            if result.priors.iter().any(|p| !p.is_finite() || *p < 0.0) { return Err("invalid prior".into()); }
            let total: f32 = result.priors.iter().sum();
            if total <= 0.0 || !total.is_finite() { return Err("nonpositive prior sum".into()); }
            n.edges = result.legal.into_iter().zip(result.priors).map(|(mv,p)| Edge { mv, prior:p/total, child:None }).collect();
        }
        Ok(result.value)
    }
    fn backup(&mut self, path: &[usize], mut v: f32) {
        for idx in path.iter().rev() { let n = &mut self.nodes[*idx]; n.visits += 1; n.sum += v as f64; v = -v; }
    }
    fn report(&self) -> Report {
        let n = &self.nodes[0];
        let mut policy: Vec<_> = n.edges.iter().map(|e| MoveStat {
            mv:e.mv.clone(), visits:e.child.map(|c| self.nodes[c].visits).unwrap_or(0), prior:e.prior
        }).collect();
        policy.sort_by(|a,b| b.visits.cmp(&a.visits).then_with(|| b.prior.total_cmp(&a.prior)));
        Report { bestmove:policy.first().map(|m|m.mv.clone()), policy, visits:n.visits,
            value:if n.visits==0 {0.0} else {(n.sum/n.visits as f64) as f32}, terminal:n.terminal.is_some() }
    }
}
#[derive(Debug, Serialize)]
pub struct MoveStat { #[serde(rename="move")] pub mv:String, pub visits:u64, pub prior:f32 }
#[derive(Debug, Serialize)]
pub struct Report { pub bestmove:Option<String>, pub policy:Vec<MoveStat>, pub visits:u64, pub value:f32, pub terminal:bool }
#[derive(Deserialize)]
pub struct SearchRequest {
    pub positions:Vec<Position>, pub visits:u64,
    #[serde(default)] pub noise:bool, #[serde(default)] pub seed:u64,
    #[serde(default="default_cpuct")] pub cpuct:f32,
}
fn default_cpuct()->f32 { 1.6 }
pub fn search(evaluator:&mut dyn Evaluator, req:SearchRequest, mut stop:impl FnMut()->bool)->Result<Vec<Report>> {
    if req.positions.is_empty() || req.positions.len()>512 || req.visits==0 || !req.cpuct.is_finite() || req.cpuct<=0.0 {
        return Err("invalid search budget/batch/cpuct".into());
    }
    let mut trees:Vec<_> = req.positions.into_iter().map(Tree::new).collect();
    for sim in 0..req.visits {
        // Always expand the roots once, even if the time budget expires during startup.
        if sim>0 && stop() { break; }
        let mut pending=vec![]; let mut queries=vec![];
        for (i,t) in trees.iter_mut().enumerate() {
            if t.nodes[0].terminal.is_some() { continue; }
            let (path,pos)=t.leaf(req.cpuct); let idx=*path.last().unwrap();
            if let Some(v)=t.nodes[idx].terminal { t.backup(&path,v); }
            else { queries.push(Query{pos,noise:req.noise&&sim==0,seed:req.seed.wrapping_add(i as u64)}); pending.push((i,path)); }
        }
        if !queries.is_empty() {
            let evaluations=evaluator.evaluate(&queries)?;
            if evaluations.len()!=pending.len() {return Err("batch length mismatch".into());}
            for ((i,path),result) in pending.into_iter().zip(evaluations) {
                let t=&mut trees[i]; let v=t.expand(*path.last().unwrap(),result)?; t.backup(&path,v);
            }
        }
        if trees.iter().all(|t|t.nodes[0].terminal.is_some()) {break;}
    }
    Ok(trees.iter().map(Tree::report).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Toy { sizes:Vec<usize> }
    impl Evaluator for Toy {
        fn evaluate(&mut self, qs:&[Query])->Result<Vec<Evaluation>> {
            self.sizes.push(qs.len());
            Ok(qs.iter().map(|q|if q.pos.moves.is_empty() {
                Evaluation { legal:vec!["a1a2".into(),"b1b2".into()],priors:vec![0.5,0.5],value:0.0,terminal:false }
            } else {
                Evaluation { legal:vec![],priors:vec![],value:if q.pos.moves[0]=="a1a2"{-1.0}else{1.0},terminal:true }
            }).collect())
        }
    }
    #[test] fn prefers_forced_win_and_batches() {
        let mut t=Toy{sizes:vec![]};
        let reports=search(&mut t,SearchRequest{positions:vec![Position::default();3],visits:64,noise:false,seed:0,cpuct:1.6},||false).unwrap();
        assert!(reports.iter().all(|r| r.bestmove.as_deref()==Some("a1a2") && r.value>0.8 && r.policy.iter().map(|x|x.visits).sum::<u64>()==63));
        assert_eq!(t.sizes[0],3);
    }
    #[test] fn respects_stop_after_root() {
        let mut t=Toy{sizes:vec![]};
        let r=search(&mut t,SearchRequest{positions:vec![Position::default()],visits:100,noise:false,seed:0,cpuct:1.6},||true).unwrap();
        assert_eq!(r[0].visits,1);
    }
}
