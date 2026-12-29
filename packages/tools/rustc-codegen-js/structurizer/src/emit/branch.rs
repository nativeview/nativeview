//! Decision-tree compilation and unused-label pruning for the structurizer emitter.

use crate::StructureError;
use crate::cfg::BlockId;
use crate::dtree::DTree;
use crate::flow::{Flow, Label, Scrut};

use super::{Emitter, Ft, SKind, Scope, Skeleton};

/// A terminator reduced to how it branches.
pub(super) enum Branching {
    Goto(BlockId),
    /// A decision tree over the scrutinee of the named block's terminator.
    Test(BlockId, DTree),
    Return,
    Unreachable,
    Throw,
}

impl Branching {
    pub(super) fn nbbranch(&self, target: BlockId) -> u32 {
        match self {
            Branching::Test(_, d) => d.nbbranch(target),
            _ => 0,
        }
    }
}

impl<S, C> Emitter<'_, S, C> {
    pub(super) fn compile_branch_or_test(
        &mut self,
        branch: Branching,
        stack: &mut Vec<Scope>,
        ft: Ft,
    ) -> Result<(bool, Vec<Skeleton>), StructureError> {
        match branch {
            Branching::Goto(b) => self.compile_branch(b, stack, ft),
            Branching::Return => Ok((true, vec![Flow::Return])),
            Branching::Unreachable => Ok((true, vec![Flow::Unreachable])),
            Branching::Throw => Ok((true, vec![Flow::Throw])),
            Branching::Test(pc, dtree) => {
                // The scrutinee is evaluated once: inline when a single test
                // reads it, bound to a temporary otherwise. A tree that tests
                // nothing still evaluates it, for its effects.
                let mut prefix = Vec::new();
                let mut scrut = match dtree.nbcomp() {
                    0 => {
                        let tmp = self.fresh_tmp();
                        prefix.push(Flow::LetTmp { tmp, value: pc });
                        None
                    }
                    1 => Some(Scrut::Payload(pc)),
                    _ => {
                        let tmp = self.fresh_tmp();
                        prefix.push(Flow::LetTmp { tmp, value: pc });
                        Some(Scrut::Tmp(tmp))
                    }
                };
                let (never, mut code) = self.compile_dtree(&dtree, &mut scrut, stack, ft)?;
                prefix.append(&mut code);
                Ok((never, prefix))
            }
        }
    }

    fn compile_dtree(
        &mut self,
        dtree: &DTree,
        scrut: &mut Option<Scrut<BlockId>>,
        stack: &mut Vec<Scope>,
        ft: Ft,
    ) -> Result<(bool, Vec<Skeleton>), StructureError> {
        match dtree {
            DTree::Branch(b) => self.compile_branch(*b, stack, ft),
            DTree::If(test, a, b) => {
                self.enter()?;
                let (never1, then_) = self.compile_dtree(a, scrut, stack, ft)?;
                let (never2, else_) = self.compile_dtree(b, scrut, stack, ft)?;
                self.leave();
                let scrut = self.take_scrut(scrut)?;
                Ok((
                    never1 && never2,
                    vec![Flow::If {
                        scrut,
                        test: *test,
                        then_: Box::new(Flow::seq(then_)),
                        else_: Box::new(Flow::seq(else_)),
                    }],
                ))
            }
            DTree::Switch { arms, default } => {
                self.enter()?;
                let label = self.fresh_label();
                let exit = self.fresh_exit();
                let depth = stack.len();
                if let Ft::Block(join) = ft {
                    stack.push(Scope { target: join, label, kind: SKind::ExitSwitch(exit) });
                }
                // The default is emitted last, so it is compiled first.
                let (mut all_never, default) =
                    self.compile_branch(*default, stack, ft).map(|(n, c)| (n, Flow::seq(c)))?;
                let mut cases: Vec<(Vec<u128>, Skeleton)> = Vec::with_capacity(arms.len());
                for (values, target) in arms.iter().rev() {
                    let (never, mut code) = self.compile_branch(*target, stack, ft)?;
                    if !never {
                        // Falling off an arm would run the next one.
                        code.push(Flow::Break(None));
                        all_never = false;
                    }
                    cases.push((values.clone(), Flow::seq(code)));
                }
                cases.reverse();
                stack.truncate(depth);
                self.leave();
                let never = !self.exit_used[exit as usize] && all_never;
                let scrut = self.take_scrut(scrut)?;
                Ok((
                    never,
                    vec![Flow::Switch {
                        scrut,
                        arms: cases,
                        default: Box::new(default),
                        label: Some(label),
                    }],
                ))
            }
        }
    }

    fn take_scrut(
        &mut self,
        scrut: &mut Option<Scrut<BlockId>>,
    ) -> Result<Scrut<BlockId>, StructureError> {
        match scrut {
            Some(Scrut::Tmp(t)) => Ok(Scrut::Tmp(*t)),
            other => other
                .take()
                .ok_or(StructureError::Internal("scrutinee read more than once")),
        }
    }

    /// Drops the labels no jump names, which is where the guarantee that every
    /// label in the output is named by some jump comes from.
    ///
    /// Emission attaches a label to every construct that could carry one and
    /// records the ones jumps ask for; this pass is the single place that
    /// decides which survive.
    pub(super) fn drop_unused_labels(&self, r: Skeleton) -> Skeleton {
        let keep = |l: Option<Label>| l.filter(|l| self.used(*l).is_some());
        match r {
            Flow::Seq(v) => {
                Flow::Seq(v.into_iter().map(|r| self.drop_unused_labels(r)).collect())
            }
            Flow::Labeled { label, body } => {
                let body = self.drop_unused_labels(*body);
                if self.used(label).is_some() {
                    Flow::Labeled { label, body: Box::new(body) }
                } else {
                    body
                }
            }
            Flow::Loop { label, body } => Flow::Loop {
                label: keep(label),
                body: Box::new(self.drop_unused_labels(*body)),
            },
            Flow::If { scrut, test, then_, else_ } => Flow::If {
                scrut,
                test,
                then_: Box::new(self.drop_unused_labels(*then_)),
                else_: Box::new(self.drop_unused_labels(*else_)),
            },
            Flow::Switch { scrut, arms, default, label } => Flow::Switch {
                scrut,
                arms: arms
                    .into_iter()
                    .map(|(v, r)| (v, self.drop_unused_labels(r)))
                    .collect(),
                default: Box::new(self.drop_unused_labels(*default)),
                label: keep(label),
            },
            Flow::Dispatch { sel, label, cases, trailing_break } => Flow::Dispatch {
                sel,
                label: keep(label),
                cases: cases
                    .into_iter()
                    .map(|(c, r)| (c, self.drop_unused_labels(r)))
                    .collect(),
                trailing_break,
            },
            r => r,
        }
    }
}
