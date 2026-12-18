//! HND: lower each design to an independent L2 topology, then compare
//! forwarding evidence under one pinned baseline and an optional proposal.
pub mod compare;
pub mod compile;
pub mod expand;
pub mod forwarding;
pub mod impact;
pub mod ir;
pub mod lab;
pub mod model;
pub mod replay;
pub mod review;
pub mod source;
