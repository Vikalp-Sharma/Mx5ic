pub mod features;
pub mod intelligence;
pub mod models;
pub mod trained_weights;

pub use features::{AudioFeatures, FeatureExtractor};
pub use intelligence::{
    AdaptiveDecision, AiReasoningTrace, InstrumentPresence, MusicGenre, MusicIntelligenceEngine,
    MusicUnderstanding,
};
pub use models::{ModelSuiteManager, ModelSuiteManifest};
