import '@m3e/web/theme';
import '@m3e/web/button';
import '@m3e/web/icon-button';
import '@m3e/web/button-group';
import '@m3e/web/split-button';
import '@m3e/web/menu';
import '@m3e/web/switch';
import '@m3e/web/slider';
import '@m3e/web/progress-indicator';
import '@m3e/web/loading-indicator';
import '@m3e/web/select';
import '@m3e/web/option';
import '@m3e/web/form-field';
import '@m3e/web/segmented-button';
import '@m3e/web/chips';
import '@m3e/web/toolbar';
import '@m3e/web/fab';
import '@m3e/web/shape';
import '@m3e/web/search';
import { M3eTooltipElement } from '@m3e/web/tooltip';

// M3E opens the popover to measure it before its asynchronous anchor pass.
// Keep that measurement in layout but out of the first visible frame.
class CaptionTooltip extends M3eTooltipElement {
  async show() {
    this.style.visibility = 'hidden';
    try {
      await super.show();
    } finally {
      this.style.removeProperty('visibility');
    }
  }
}
customElements.define('vstar-caption-tooltip', CaptionTooltip);
