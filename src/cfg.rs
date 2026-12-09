//! Bounded forward-only CFG admission, including two-edge typed phi nodes.
//! No loops or general native CFG emission yet.
use super::{Error, Ssa, MAX_TOKENS};
const MAX_BLOCKS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ty { I64, Bool }
#[derive(Clone, Copy, Debug)]
enum Value { Int, Bool, Checked(usize,usize), Equal(usize,usize), Phi { ty:Ty, edges:[(usize,usize);2] } }
#[derive(Clone, Copy, Debug)]
struct Def { id:usize, value:Value }
#[derive(Clone, Copy, Debug)]
enum Term { Return(usize), Jump(usize), Branch { condition:usize, yes:usize, no:usize } }
struct Block { defs:Vec<Def>, term:Term }
#[derive(Clone, Copy)]
struct Site { block:usize, position:usize, ty:Ty }

// Strict forward edges give a topological order; each reachable block's
// dominators are the intersection of its predecessors plus itself.
fn verify(blocks:&[Block])->Result<(),Error> {
    if blocks.is_empty() {return Err(Error::Syntax);}
    if blocks.len()>MAX_BLOCKS {return Err(Error::Limit);}
    let mut incoming=vec![Vec::<usize>::new();blocks.len()];
    for (i,b) in blocks.iter().enumerate() {
        let mut edge=|target:usize|->Result<(),Error>{
            if target<=i || target>=blocks.len() {return Err(Error::Syntax);}
            incoming[target].push(i);
            Ok(())
        };
        match b.term {
            Term::Return(_)=>{},
            Term::Jump(target)=>edge(target)?,
            Term::Branch{yes,no,..}=>{
                if yes==no {return Err(Error::Syntax);}
                edge(yes)?; edge(no)?;
            }
        }
    }
    let mut dom=vec![0u64;blocks.len()];
    dom[0]=1;
    for i in 1..blocks.len() {
        if incoming[i].is_empty() {return Err(Error::Syntax);}
        let mut common=u64::MAX;
        for &p in &incoming[i] {common &= dom[p];}
        dom[i]=common | (1u64<<i);
    }
    let mut sites=[None::<Site>;MAX_TOKENS];
    let mut count=0usize;
    for (block,b) in blocks.iter().enumerate() {
        let check=|sites:&[Option<Site>],id:usize,position:usize,expected:Ty|->Result<(),Error>{
            let s=sites.get(id).and_then(|s|*s).ok_or(Error::Syntax)?;
            if s.ty!=expected {return Err(Error::Syntax);}
            if s.block==block {
                if s.position>=position {return Err(Error::Syntax);}
            } else if dom[block] & (1u64<<s.block)==0 {return Err(Error::Syntax);}
            Ok(())
        };
        let mut ordinary_seen=false;
        for (position,d) in b.defs.iter().enumerate() {
            if count>=MAX_TOKENS || d.id>=MAX_TOKENS {return Err(Error::Limit);}
            if sites[d.id].is_some() {return Err(Error::Syntax);}
            if !matches!(d.value,Value::Phi{..}) {ordinary_seen=true;}
            let ty=match d.value {
                Value::Phi{ty,edges}=>{
                    if ordinary_seen || incoming[block].len()!=2 {return Err(Error::Syntax);}
                    let [(a,x),(b,y)]=edges;
                    let p=incoming[block][0];
                    let q=incoming[block][1];
                    if !((a==p && b==q)||(a==q && b==p)) {return Err(Error::Syntax);}
                    for (pred,id) in [(a,x),(b,y)] {
                        let site=sites.get(id).and_then(|s|*s).ok_or(Error::Syntax)?;
                        if site.ty!=ty || dom[pred] & (1u64<<site.block)==0 {
                            return Err(Error::Syntax);
                        }
                    }
                    ty
                }
                Value::Int=>Ty::I64,
                Value::Bool=>Ty::Bool,
                Value::Checked(a,b)|Value::Equal(a,b)=>{
                    check(&sites,a,position,Ty::I64)?;
                    check(&sites,b,position,Ty::I64)?;
                    if matches!(d.value,Value::Equal(..)) {Ty::Bool} else {Ty::I64}
                }
            };
            sites[d.id]=Some(Site{block,position,ty});
            count+=1;
        }
        match b.term {
            Term::Return(id)=>check(&sites,id,b.defs.len(),Ty::I64)?,
            Term::Branch{condition,..}=>check(&sites,condition,b.defs.len(),Ty::Bool)?,
            Term::Jump(_)=>{},
        }
    }
    Ok(())
}

pub(super) fn validate_scalar(ssa:&[Ssa],result:usize)->Result<(),Error> {
    if ssa.len()>MAX_TOKENS {return Err(Error::Limit);}
    let defs=ssa.iter().enumerate().map(|(id,inst)|Def{id,value:match *inst {
        Ssa::Const(_)=>Value::Int,
        Ssa::Binary{lhs,rhs,..}=>Value::Checked(lhs,rhs),
    }}).collect();
    verify(&[Block{defs,term:Term::Return(result)}])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn d(id:usize,value:Value)->Def {Def{id,value}}
    fn diamond(use_id:usize)->Vec<Block> {
        vec![
            Block{defs:vec![d(0,Value::Int),d(1,Value::Bool)],term:Term::Branch{condition:1,yes:1,no:2}},
            Block{defs:vec![d(2,Value::Int)],term:Term::Jump(3)},
            Block{defs:vec![d(3,Value::Int)],term:Term::Jump(3)},
            Block{defs:vec![d(4,Value::Checked(use_id,0))],term:Term::Return(4)},
        ]
    }
    #[test]
    fn diamond_rejects_non_dominating_uses_and_wrong_types() {
        for id in 0..=5 {assert_eq!(verify(&diamond(id)).is_ok(),id==0);}
    }
    #[test]
    fn structural_and_type_controls() {
        let mut b=diamond(0);
        b[1].term=Term::Jump(0); assert!(verify(&b).is_err());
        b[1].term=Term::Jump(4); assert!(verify(&b).is_err());
        b[1].term=Term::Jump(3);
        b[0].term=Term::Jump(1); assert!(verify(&b).is_err());
        b[0].term=Term::Branch{condition:0,yes:1,no:2}; assert!(verify(&b).is_err());
        b[0].term=Term::Branch{condition:1,yes:1,no:1}; assert!(verify(&b).is_err());
        b[0].term=Term::Branch{condition:1,yes:1,no:2};
        b[2].defs[0].id=2; assert!(verify(&b).is_err());
        b[2].defs[0].id=3;
        b[0].defs[1].value=Value::Equal(0,0); assert!(verify(&b).is_ok());
        b[0].defs[0].value=Value::Checked(0,0); assert!(verify(&b).is_err());
    }
    #[test]
    fn limits_and_empty_graph() {
        assert!(verify(&[]).is_err());
        assert!(verify(&(0..65).map(|_|Block{defs:vec![],term:Term::Return(0)}).collect::<Vec<_>>()).is_err());
        assert!(verify(&[Block{defs:vec![d(MAX_TOKENS,Value::Int)],term:Term::Return(0)}]).is_err());
    }
}

#[cfg(test)]
mod phi_tests {
    use super::*;
    fn d(id:usize,value:Value)->Def {Def{id,value}}
    fn graph(edges:[(usize,usize);2],ty:Ty)->Vec<Block>{
        vec![
            Block{defs:vec![d(0,Value::Int),d(1,Value::Bool)],term:Term::Branch{condition:1,yes:1,no:2}},
            Block{defs:vec![d(2,Value::Int)],term:Term::Jump(3)},
            Block{defs:vec![d(3,Value::Int)],term:Term::Jump(3)},
            Block{defs:vec![d(4,Value::Phi{ty,edges})],term:Term::Return(4)},
        ]
    }
    #[test]
    fn exhaustive_two_edge_join_admission(){
        let mut count=0;
        for a in 0..=4 {for b in 0..=4 {for x in 0..=5 {for y in 0..=5 {
            let available=|pred,id| id==0 || (pred==1 && id==2) || (pred==2 && id==3);
            let expected=((a==1 && b==2)||(a==2 && b==1)) && available(a,x) && available(b,y);
            assert_eq!(verify(&graph([(a,x),(b,y)],Ty::I64)).is_ok(),expected);
            count+=1;
        }}}}
        assert_eq!(count,900);
    }
    #[test]
    fn phi_prefix_and_type_controls(){
        assert!(verify(&graph([(1,2),(2,3)],Ty::I64)).is_ok());
        assert!(verify(&graph([(1,3),(2,2)],Ty::I64)).is_err());
        assert!(verify(&graph([(1,1),(2,3)],Ty::I64)).is_err());
        assert!(verify(&graph([(1,2),(2,3)],Ty::Bool)).is_err());
        let mut g=graph([(1,2),(2,3)],Ty::I64);
        g[3].defs.insert(0,d(5,Value::Int));
        assert!(verify(&g).is_err());
        let mut g=graph([(1,2),(2,3)],Ty::I64);
        g[1].term=Term::Return(2);
        assert!(verify(&g).is_err());
        let mut g=graph([(1,2),(2,3)],Ty::I64);
        g[3].defs.push(d(5,Value::Checked(4,0)));
        g[3].term=Term::Return(5);
        assert!(verify(&g).is_ok());
    }
}
