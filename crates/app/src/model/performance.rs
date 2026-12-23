//! The same source can be opened from several layers. Follow the layer's
//! controls through inspection and Back without changing the source clock.
use super::*;
use review_core::{PerformanceLink, PerformanceSample};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PerformanceView {
  pub(crate) link: PerformanceLink,
  pub(crate) enabled: bool,
}

impl Model {
  pub(crate) fn performance(&self) -> Option<&PerformanceView> {
    self
      .navigation
      .performance
      .as_ref()
      .filter(|v| self.source.as_ref() == Some(v.link.target()))
  }

  pub(crate) fn driving_layer(&self) -> Option<&PerformanceLink> {
    self.performance().filter(|v| v.enabled).map(|v| &v.link)
  }

  pub(crate) fn sample_performance<'p>(
    &self,
    project: &'p Project,
    input: Time,
  ) -> Option<PerformanceSample<'p>> {
    self.driving_layer()?.sample(project, input)
  }

  pub(crate) fn follow_performance(&mut self, link: PerformanceLink) {
    self.navigation.performance = Some(PerformanceView {
      link,
      enabled: true,
    });
  }

  pub(crate) fn set_performance(&mut self, enabled: bool) -> Result<()> {
    let view = self
      .navigation
      .performance
      .as_mut()
      .context("open a controlled layer first")?;
    ensure!(
      self.source.as_ref() == Some(view.link.target()),
      "the selected input changed"
    );
    view.enabled = enabled;
    Ok(())
  }
}
