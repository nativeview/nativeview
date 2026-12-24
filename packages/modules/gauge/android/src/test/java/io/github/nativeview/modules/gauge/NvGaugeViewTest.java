package io.github.nativeview.modules.gauge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import org.junit.jupiter.api.Test;

class NvGaugeViewTest {
    @Test
    void modelAndFromRowPreserveDefaultsAndNormalization() {
        final GaugeModel model = new GaugeModel(
                72.0f, 0.0f, 100.0f, GaugeModel.Style.CIRCULAR_CAPACITY, "Battery", "72%", true, 0xFF59C734);
        assertEquals(0.72f, model.normalizedFraction(), 1e-5f);
        assertTrue(model.style().isCircular());
        assertTrue(model.style().isCapacity());
        assertFalse(model.style().isLinear());
        assertEquals("Battery", model.label());
        assertEquals("72%", model.valueText());
        assertTrue(model.hasTint());
    }
}
