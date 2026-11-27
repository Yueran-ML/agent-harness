//! The passes of Fusion's AI nodes (video spec §14.5): Magic Mask, Depth Map, Relight and Object
//! Removal drawn from the planes of a composition ([`crate::plane`]). V3-14 writes them; until
//! then a composition passes such a node's input on, as its plan does any kind it has no pass for.
