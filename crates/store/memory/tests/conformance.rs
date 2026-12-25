use aperture_store_memory::*; use aperture_testkit as t;
#[test] fn graph() { let s = MemoryGraph::default(); t::graph_store(&s); for seed in 0..40 { t::graph_store_random(&s, seed, 40) } }
#[test] fn text() { t::text_index(&MemoryText::default()) }
#[test] fn facts() { t::fact_store(&MemoryFacts::default()) }
#[test] fn metrics() { t::metric_store(&MemoryMetrics::default()) }
#[test] fn annotations() { t::annotation_log(&MemoryAnnotations::default()) }
