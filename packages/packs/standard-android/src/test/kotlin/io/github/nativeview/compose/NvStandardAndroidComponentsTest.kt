package io.github.nativeview.compose

import io.github.nativeview.host.OptionList
import android.graphics.Bitmap
import android.graphics.drawable.BitmapDrawable
import android.view.View
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.SeekBar
import android.widget.Spinner
import android.widget.Switch
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Canvas
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.drawscope.CanvasDrawScope
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import io.github.nativeview.android.NvAndroidPaintView
import io.github.nativeview.android.NvSceneRenderer
import io.github.nativeview.android.TestResourceHost
import io.github.nativeview.android.TestScene
import io.github.nativeview.host.Rgba
import io.github.nativeview.host.generated.NvTables
import io.github.nativeview.modules.glass.NvGlassSurfaceView
import io.github.nativeview.modules.glass.compose.NvGlassComposeComponent
import io.github.nativeview.modules.glass.compose.NvGlassSnapshot
import io.github.nativeview.modules.glass.generated.NvGlassPolicy
import io.github.nativeview.modules.glass.generated.NvGlassTables
import io.github.nativeview.modules.button.NvButtonAndroidComponent
import io.github.nativeview.modules.button.compose.NvButtonComposeComponent
import io.github.nativeview.modules.button.compose.NvButtonSnapshot
import io.github.nativeview.modules.button.generated.NvButtonTables
import io.github.nativeview.modules.canvas.CanonicalParity96x96
import io.github.nativeview.modules.canvas.DrawList
import io.github.nativeview.modules.canvas.NvCanvasAndroidComponent
import io.github.nativeview.modules.canvas.compose.NvCanvasComposeComponent
import io.github.nativeview.modules.canvas.generated.NvCanvasTables
import io.github.nativeview.modules.charts.ChartLayout
import io.github.nativeview.modules.charts.ChartModel
import io.github.nativeview.modules.charts.ChartTestFixtures
import io.github.nativeview.modules.charts.NvChartsAndroidComponent
import io.github.nativeview.modules.charts.compose.NvChartsComposeComponent
import io.github.nativeview.modules.charts.generated.NvChartsTables
import io.github.nativeview.modules.checkbox.compose.NvCheckboxComposeComponent
import io.github.nativeview.modules.checkbox.compose.NvCheckboxSnapshot
import io.github.nativeview.modules.checkbox.generated.NvCheckboxTables
import io.github.nativeview.modules.checkbox.generated.NvCheckboxValues.CheckboxState
import io.github.nativeview.modules.color_picker.compose.NvColorPickerComposeComponent
import io.github.nativeview.modules.color_picker.compose.NvColorPickerSnapshot
import io.github.nativeview.modules.color_picker.generated.NvColorPickerTables
import io.github.nativeview.modules.date_picker.compose.NvDatePickerComposeComponent
import io.github.nativeview.modules.date_picker.compose.NvDatePickerSnapshot
import io.github.nativeview.modules.date_picker.generated.NvDatePickerTables
import io.github.nativeview.modules.datetext.NvDateTextAndroidComponent
import io.github.nativeview.modules.datetext.compose.NvDateTextComposeComponent
import io.github.nativeview.modules.datetext.generated.NvDateTextTables
import io.github.nativeview.modules.gauge.NvGaugeAndroidComponent
import io.github.nativeview.modules.gauge.compose.NvGaugeComposeComponent
import io.github.nativeview.modules.gauge.generated.NvGaugeTables
import io.github.nativeview.modules.gpu_canvas.GpuSurfaceFrameStore
import io.github.nativeview.modules.gpu_canvas.NvGpuSurfaceAndroidComponent
import io.github.nativeview.modules.gpu_canvas.compose.NvGpuSurfaceComposeComponent
import io.github.nativeview.modules.gpu_canvas.compose.NvGpuSurfaceSnapshot
import io.github.nativeview.modules.gpu_canvas.generated.NvGpuCanvasTables
import io.github.nativeview.modules.image.ImageSource
import io.github.nativeview.modules.image.NvBitmapCache
import io.github.nativeview.modules.image.NvImageAndroidComponent
import io.github.nativeview.modules.image.compose.NvImageComposeComponent
import io.github.nativeview.modules.image.compose.NvImageSnapshot
import io.github.nativeview.modules.image.compose.NvImageSourceData
import io.github.nativeview.modules.image.generated.NvImageTables
import io.github.nativeview.modules.image.imageSourceBytes
import io.github.nativeview.modules.nativecomponent.compose.NvNativeComponentComposeComponent
import io.github.nativeview.modules.nativecomponent.compose.NvNativeComponentSnapshot
import io.github.nativeview.modules.nativecomponent.generated.NvNativeComponentTables
import io.github.nativeview.modules.progress.NvProgressAndroidComponent
import io.github.nativeview.modules.progress.compose.NvProgressComposeComponent
import io.github.nativeview.modules.progress.compose.NvProgressSnapshot
import io.github.nativeview.modules.progress.generated.NvProgressTables
import io.github.nativeview.modules.segmented_control.SegmentedControlModel
import io.github.nativeview.modules.segmented_control.compose.NvSegmentedControlComposeComponent
import io.github.nativeview.modules.segmented_control.compose.NvSegmentedControlSnapshot
import io.github.nativeview.modules.segmented_control.generated.NvSegmentedControlTables
import io.github.nativeview.modules.stepper.compose.NvStepperComposeComponent
import io.github.nativeview.modules.stepper.compose.NvStepperSnapshot
import io.github.nativeview.modules.stepper.generated.NvStepperTables
import io.github.nativeview.modules.time_picker.compose.NvTimePickerComposeComponent
import io.github.nativeview.modules.time_picker.compose.NvTimePickerSnapshot
import io.github.nativeview.modules.time_picker.generated.NvTimePickerTables
import io.github.nativeview.modules.select.SelectModel
import io.github.nativeview.modules.select.compose.NvSelectComposeComponent
import io.github.nativeview.modules.select.compose.NvSelectSnapshot
import io.github.nativeview.modules.select.generated.NvSelectTables
import io.github.nativeview.modules.shader.NvShaderAndroidComponent
import io.github.nativeview.modules.shader.ShaderFlags
import io.github.nativeview.modules.shader.compose.NvShaderComposeComponent
import io.github.nativeview.modules.shader.generated.NvShaderTables
import io.github.nativeview.modules.slider.compose.NvSliderComposeComponent
import io.github.nativeview.modules.slider.compose.NvSliderSnapshot
import io.github.nativeview.modules.slider.generated.NvSliderTables
import io.github.nativeview.modules.svg.NvSvgAndroidComponent
import io.github.nativeview.modules.svg.SvgFixture
import io.github.nativeview.modules.svg.SvgPicture
import io.github.nativeview.modules.svg.compose.NvSvgComposeComponent
import io.github.nativeview.modules.svg.generated.NvSvgTables
import io.github.nativeview.modules.textinput.NvTextInputAndroidComponent
import io.github.nativeview.modules.textinput.compose.NvTextInputComposeComponent
import io.github.nativeview.modules.textinput.compose.NvTextInputSnapshot
import io.github.nativeview.modules.textinput.generated.NvTextInputTables
import io.github.nativeview.modules.toggle.NvToggleAndroidComponent
import io.github.nativeview.modules.toggle.compose.NvToggleComposeComponent
import io.github.nativeview.modules.toggle.compose.NvToggleSnapshot
import io.github.nativeview.modules.toggle.generated.NvToggleTables
import io.github.nativeview.video.AndroidVideoHost
import io.github.nativeview.webview.AndroidWebViewHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class NvStandardAndroidComponentsTest {
    private fun packRgba(r: Int, g: Int, b: Int, a: Int): Int =
        (r and 0xFF) or ((g and 0xFF) shl 8) or ((b and 0xFF) shl 16) or ((a and 0xFF) shl 24)

    private fun countNonBgComposePlot(img: ImageBitmap, plot: ChartLayout.Rect, bgArgb: Int): Int {
        val pm = img.toPixelMap()
        val x0 = plot.x.toInt().coerceAtLeast(0)
        val y0 = plot.y.toInt().coerceAtLeast(0)
        val x1 = kotlin.math.ceil(plot.right().toDouble()).toInt().coerceAtMost(img.width)
        val y1 = kotlin.math.ceil(plot.bottom().toDouble()).toInt().coerceAtMost(img.height)
        var count = 0
        for (y in y0 until y1) {
            for (x in x0 until x1) {
                if (pm[x, y].toArgb() != bgArgb) count++
            }
        }
        return count
    }

    private fun drawAndroidBitmap(v: View, w: Int, h: Int): Bitmap {
        v.measure(
            View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY),
            View.MeasureSpec.makeMeasureSpec(h, View.MeasureSpec.EXACTLY),
        )
        v.layout(0, 0, w, h)
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        v.draw(android.graphics.Canvas(bmp))
        return bmp
    }

    private fun countNonZeroAndroid(bmp: Bitmap): Int {
        var count = 0
        for (y in 0 until bmp.height) {
            for (x in 0 until bmp.width) {
                if ((bmp.getPixel(x, y) ushr 24) != 0) count++
            }
        }
        return count
    }

    private fun countNonZeroCompose(img: ImageBitmap): Int {
        val pm = img.toPixelMap()
        var count = 0
        for (y in 0 until img.height) {
            for (x in 0 until img.width) {
                if ((pm[x, y].toArgb() ushr 24) != 0) count++
            }
        }
        return count
    }

    private fun pngBytes(argb: Int, w: Int = 4, h: Int = 4): ByteArray {
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).apply { eraseColor(argb) }
        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 100, out)
        return out.toByteArray()
    }

    @Test
    fun standardPackRegistersResolvesAndPaintsAllEightComponentsInOneScene() {
        val compose = NvStandardAndroidComponents.composeRegistry()
        val android = NvStandardAndroidComponents.androidRegistry()
        assertEquals(24, compose.size)
        assertEquals(24, android.size())

        val svgBytes = SvgFixture.picture
        val chartSpecBytes = ChartTestFixtures.sampleSpec(ChartModel.Kind.BAR)
        val chartSpecDecoded = ChartModel.Spec.decode(chartSpecBytes)!!
        val chartPlot = ChartLayout.computePlotRect(chartSpecDecoded, 200f, 90f, 1f)
        val defaultBgArgb = Rgba.toArgb(ChartModel.Palette.DEFAULT_DARK.bg)

        val scene = TestScene(capacity = 28, frameId = 1L, epoch = 1)
            .node(2, 1, 0f, 0f, 100f, 100f) // svg
            .node(4, 1, 200f, 0f, 60f, 32f) // toggle
            .node(5, 1, 270f, 0f, 80f, 80f) // gauge
            .node(6, 1, 0f, 110f, 100f, 16f) // progress
            .node(7, 1, 110f, 110f, 140f, 32f) // date-text
            .node(8, 1, 0f, 150f, 200f, 90f) // charts
            .node(9, 1, 210f, 150f, 40f, 40f) // image
            .node(10, 1, 0f, 250f, 200f, 40f) // text-input
            .node(11, 1, 210f, 250f, 120f, 38f) // button
            .node(12, 1, 0f, 300f, 28f, 28f) // checkbox
            .node(13, 1, 40f, 300f, 160f, 28f) // slider
            .node(14, 1, 0f, 340f, 180f, 36f) // select
            .node(15, 1, 190f, 340f, 160f, 36f) // date-picker
            .node(16, 1, 0f, 384f, 200f, 32f) // segmented-control
            .node(17, 1, 210f, 384f, 44f, 32f) // color-picker
            .node(18, 1, 0f, 424f, 156f, 36f) // time-picker
            .node(19, 1, 170f, 424f, 94f, 32f) // stepper
            .node(20, 1, 0f, 468f, 40f, 40f) // gpu-surface
            .node(21, 1, 50f, 470f, 120f, 48f) // blur
            .node(22, 1, 0f, 520f, 96f, 96f) // canvas
            .node(23, 1, 110f, 520f, 48f, 48f) // shader
            .node(24, 1, 170f, 520f, 100f, 40f) // native-component

        scene.table(NvTables.Typography.KEY, NvTables.Typography.WORDS)
            .set(1, NvTables.Typography.COLOR, packRgba(240, 240, 245, 255))
            .set(1, NvTables.Typography.FONT_SIZE, 16f)
        val svgTbl = scene.table(NvSvgTables.Svg.KEY, NvSvgTables.Svg.WORDS)
        val toggleTbl = scene.table(NvToggleTables.Toggle.KEY, NvToggleTables.Toggle.WORDS)
        val gaugeTbl = scene.table(NvGaugeTables.Gauge.KEY, NvGaugeTables.Gauge.WORDS)
        val progressTbl = scene.table(NvProgressTables.Progress.KEY, NvProgressTables.Progress.WORDS)
        val dateTextTbl = scene.table(NvDateTextTables.DateText.KEY, NvDateTextTables.DateText.WORDS)
        val chartsTbl = scene.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
        val imageTbl = scene.table(NvImageTables.Image.KEY, NvImageTables.Image.WORDS).withDefaults(NvImageTables.Image.defaults())
        val inputTbl = scene.table(NvTextInputTables.TextInput.KEY, NvTextInputTables.TextInput.WORDS)
        val buttonTbl = scene.table(NvButtonTables.Button.KEY, NvButtonTables.Button.WORDS)
        val checkboxTbl = scene.table(NvCheckboxTables.Checkbox.KEY, NvCheckboxTables.Checkbox.WORDS)
        val sliderTbl = scene.table(NvSliderTables.Slider.KEY, NvSliderTables.Slider.WORDS)
        val selectTbl = scene.table(NvSelectTables.Select.KEY, NvSelectTables.Select.WORDS)
        val datePickerTbl = scene.table(NvDatePickerTables.DatePicker.KEY, NvDatePickerTables.DatePicker.WORDS)
        val segTbl = scene.table(NvSegmentedControlTables.SegmentedControl.KEY, NvSegmentedControlTables.SegmentedControl.WORDS)
        val cpTbl = scene.table(NvColorPickerTables.ColorPicker.KEY, NvColorPickerTables.ColorPicker.WORDS)
        val tpTbl = scene.table(NvTimePickerTables.TimePicker.KEY, NvTimePickerTables.TimePicker.WORDS)
        val stTbl = scene.table(NvStepperTables.Stepper.KEY, NvStepperTables.Stepper.WORDS)
        val gpuTbl = scene.table(NvGpuCanvasTables.GpuSurface.KEY, NvGpuCanvasTables.GpuSurface.WORDS)
        val glassTbl = scene.table(NvGlassTables.Glass.KEY, NvGlassTables.Glass.WORDS).withDefaults(NvGlassTables.Glass.defaults())
        val canvasTbl = scene.table(NvCanvasTables.Canvas.KEY, NvCanvasTables.Canvas.WORDS)
        val shaderTbl = scene.table(NvShaderTables.Shader.KEY, NvShaderTables.Shader.WORDS)
        val ncTbl = scene.table(NvNativeComponentTables.NativeComponent.KEY, NvNativeComponentTables.NativeComponent.WORDS)

        svgTbl.set(2, NvSvgTables.Svg.PICTURE, 10)
        toggleTbl.set(4, NvToggleTables.Toggle.CHECKED, true)
        gaugeTbl.set(5, NvGaugeTables.Gauge.VALUE, 75f)
            .set(5, NvGaugeTables.Gauge.MIN, 0f)
            .set(5, NvGaugeTables.Gauge.MAX, 100f)
            .set(5, NvGaugeTables.Gauge.STYLE, NvGaugeTables.Values.GaugeStyle.CIRCULAR)
            .set(5, NvGaugeTables.Gauge.VALUE_TEXT, "75%")
        progressTbl.set(6, NvProgressTables.Progress.VALUE, 60f)
            .set(6, NvProgressTables.Progress.TOTAL, 100f)
            .set(6, NvProgressTables.Progress.TINT, packRgba(59, 130, 246, 255))
        dateTextTbl.set(7, NvDateTextTables.DateText.TARGET_EPOCH_S, 1_781_526_600L)
            .set(7, NvDateTextTables.DateText.MODE, NvDateTextTables.Values.DateTextMode.DATE)
        chartsTbl.set(8, NvChartsTables.Chart.SPEC, 12)
            .set(8, NvChartsTables.Chart.TITLE, "Bench")
        imageTbl.set(9, NvImageTables.Image.SRC, 13)
            .set(9, NvImageTables.Image.ALT, "Pack image")
        inputTbl.set(10, NvTextInputTables.TextInput.VALUE, "hello pack")
            .set(10, NvTextInputTables.TextInput.PLACEHOLDER, "Enter text")
        buttonTbl.set(11, NvButtonTables.Button.LABEL, "Pack Save")
        checkboxTbl.set(12, NvCheckboxTables.Checkbox.STATE, CheckboxState.CHECKED)
        sliderTbl.set(13, NvSliderTables.Slider.VALUE, 40f).set(13, NvSliderTables.Slider.MAX, 100f)
        selectTbl.set(14, NvSelectTables.Select.OPTIONS, 14)
            .set(14, NvSelectTables.Select.SELECTED_INDEX, 0)
        datePickerTbl.set(15, NvDatePickerTables.DatePicker.VALUE, 20261207)
        segTbl.set(16, NvSegmentedControlTables.SegmentedControl.OPTIONS, 15)
            .set(16, NvSegmentedControlTables.SegmentedControl.SELECTED_INDEX, 1)
        cpTbl.set(17, NvColorPickerTables.ColorPicker.VALUE, Rgba.pack(37, 99, 235, 255))
        tpTbl.set(18, NvTimePickerTables.TimePicker.VALUE, 52_200)
            .set(18, NvTimePickerTables.TimePicker.STEP_SECONDS, 60)
            .set(18, NvTimePickerTables.TimePicker.USE_24H, true)
        stTbl.set(19, NvStepperTables.Stepper.VALUE, 4f)
            .set(19, NvStepperTables.Stepper.MIN, 0f)
            .set(19, NvStepperTables.Stepper.MAX, 10f)
            .set(19, NvStepperTables.Stepper.STEP, 1f)
        gpuTbl.set(20, NvGpuCanvasTables.GpuSurface.SURFACE_ID, 77)
            .set(20, NvGpuCanvasTables.GpuSurface.FRAME_REV, 1)
        glassTbl.set(21, NvGlassTables.Glass.VARIANT, NvGlassTables.Values.GlassVariant.TINTED)
            .set(21, NvGlassTables.Glass.GLASS_FLAGS, NvGlassPolicy.GLASS_FLAG_INTERACTIVE)
            .set(21, NvGlassTables.Glass.TINT, packRgba(30, 80, 180, 128))
        canvasTbl.set(22, NvCanvasTables.Canvas.DRAW_LIST, 16)
        shaderTbl.set(23, NvShaderTables.Shader.PRESET, NvShaderTables.Values.ShaderPreset.AURORA_GLOW)
            .set(23, NvShaderTables.Shader.TIME_S, 0.5f)
            .set(23, NvShaderTables.Shader.SHADER_FLAGS, ShaderFlags.CLIP_TO_BOUNDS)
        ncTbl.set(24, NvNativeComponentTables.NativeComponent.COMPONENT, "StandardPackWidget")

        scene.primary(2, 1)
            .primary(4, 2)
            .primary(5, 3)
            .primary(6, 4)
            .primary(7, 5)
            .primary(8, 6)
            .primary(9, 7)
            .primary(10, 8)
            .primary(11, 9)
            .primary(12, 10)
            .primary(13, 11)
            .primary(14, 12)
            .primary(15, 13)
            .primary(16, 14)
            .primary(17, 15)
            .primary(18, 16)
            .primary(19, 17)
            .primary(20, 18)
            .primary(21, 19)
            .primary(22, 20)
            .primary(23, 21)
            .primary(24, 22)

        val canvasDrawList = CanonicalParity96x96.buildDrawList()

        val selectOptBytes = SelectModel.encodeOptions(listOf(OptionList.Option("a", "Alpha", false)))!!
        val segOptBytes = SegmentedControlModel.encodeOptions(
            listOf(
                OptionList.Option("a", "Day", false),
                OptionList.Option("b", "Week", false),
            ),
        )!!
        val imgColor = 0xFF0EA5E9.toInt()
        val imgPng = pngBytes(imgColor)
        val imgWire = imageSourceBytes(1, imgPng)
        val composeLookup = { id: Int ->
            when (id) {
                10 -> NvResource(SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
                12 -> NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
                13 -> NvResource(ImageSource.KIND, imgWire)
                14 -> NvResource(NvSelectTables.Select.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(selectOptBytes))
                15 -> NvResource(NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(segOptBytes))
                16 -> NvResource(DrawList.KIND, canvasDrawList.duplicate())
                else -> null
            }
        }

        // 1. Jetpack Compose: paint leaves draw pixels; native-view leaves capture typed snapshots.
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), composeLookup, state, compose)
        val expectedCompose = listOf(
            2 to Pair(NvSvgComposeComponent::class.java, 100 to 100),
            5 to Pair(NvGaugeComposeComponent::class.java, 80 to 80),
            7 to Pair(NvDateTextComposeComponent::class.java, 140 to 32),
            8 to Pair(NvChartsComposeComponent::class.java, 200 to 90),
            22 to Pair(NvCanvasComposeComponent::class.java, 96 to 96),
            23 to Pair(NvShaderComposeComponent::class.java, 48 to 48),
        )
        for ((idx, spec) in expectedCompose) {
            val (klass, dims) = spec
            val node = state[scene.id(idx)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as? NvComposePaintComponent
            assertNotNull("Compose component resolved for node $idx", comp)
            assertTrue("Compose class for node $idx", klass.isInstance(comp))
            val snap = node.component
            assertNotNull("Compose snapshot captured for node $idx", snap)
            val img = ImageBitmap(dims.first, dims.second)
            val painter = comp!!.createPainter()
            CanvasDrawScope().draw(
                Density(1f),
                LayoutDirection.Ltr,
                Canvas(img),
                Size(dims.first.toFloat(), dims.second.toFloat()),
            ) {
                painter.draw(this, snap!!)
            }
            if (idx == 8) {
                val nonBg = countNonBgComposePlot(img, chartPlot, defaultBgArgb)
                assertTrue("Compose chart node painted non-background plot pixels ($nonBg)", nonBg > 40)
            } else {
                val px = countNonZeroCompose(img)
                assertTrue("Compose node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
            }
        }

        val imgNode = state[scene.id(9)]!!
        assertTrue(compose.componentAtSlot(imgNode.componentSlot) is NvImageComposeComponent)
        val imgSnap = imgNode.component as NvImageSnapshot
        val encoded = imgSnap.source as NvImageSourceData.Encoded
        val composeDecoded = NvBitmapCache(4 * 1024 * 1024).peekOrDecodeTiny(
            RuntimeEnvironment.getApplication(),
            NvBitmapCache.encodedKey(imgSnap.resourceId, encoded.bytes.bytes),
            encoded.bytes.bytes,
            null,
            40,
            40,
            imgSnap.framing.fit,
        )
        assertNotNull("Compose image decoded real inline PNG", composeDecoded)
        assertEquals(imgColor, composeDecoded!!.getPixel(1, 1))

        val inputNode = state[scene.id(10)]!!
        assertTrue(compose.componentAtSlot(inputNode.componentSlot) is NvTextInputComposeComponent)
        val inputSnap = inputNode.component as NvTextInputSnapshot
        assertEquals("hello pack", inputSnap.value)
        assertEquals("Enter text", inputSnap.placeholder)

        val buttonNode = state[scene.id(11)]!!
        assertTrue(compose.componentAtSlot(buttonNode.componentSlot) is NvButtonComposeComponent)
        val buttonSnap = buttonNode.component as NvButtonSnapshot
        assertEquals("Pack Save", buttonSnap.label)

        val toggleNode = state[scene.id(4)]!!
        assertTrue(compose.componentAtSlot(toggleNode.componentSlot) is NvToggleComposeComponent)
        val toggleSnap = toggleNode.component as NvToggleSnapshot
        assertTrue(toggleSnap.checked)

        val progressNode = state[scene.id(6)]!!
        assertTrue(compose.componentAtSlot(progressNode.componentSlot) is NvProgressComposeComponent)
        val progressSnap = progressNode.component as NvProgressSnapshot
        assertEquals(60f, progressSnap.value, 0.001f)
        assertEquals(100f, progressSnap.total, 0.001f)

        val cbNode = state[scene.id(12)]!!
        assertTrue(compose.componentAtSlot(cbNode.componentSlot) is NvCheckboxComposeComponent)
        assertEquals(CheckboxState.CHECKED, (cbNode.component as NvCheckboxSnapshot).state)

        val slNode = state[scene.id(13)]!!
        assertTrue(compose.componentAtSlot(slNode.componentSlot) is NvSliderComposeComponent)
        assertEquals(40f, (slNode.component as NvSliderSnapshot).value, 0.001f)

        val selNode = state[scene.id(14)]!!
        assertTrue(compose.componentAtSlot(selNode.componentSlot) is NvSelectComposeComponent)
        assertEquals(0, (selNode.component as NvSelectSnapshot).selectedIndex)

        val dpNode = state[scene.id(15)]!!
        assertTrue(compose.componentAtSlot(dpNode.componentSlot) is NvDatePickerComposeComponent)
        assertEquals(20261207, (dpNode.component as NvDatePickerSnapshot).value)

        val segNode = state[scene.id(16)]!!
        assertTrue(compose.componentAtSlot(segNode.componentSlot) is NvSegmentedControlComposeComponent)
        assertEquals(1, (segNode.component as NvSegmentedControlSnapshot).selectedIndex)

        val cpNode = state[scene.id(17)]!!
        assertTrue(compose.componentAtSlot(cpNode.componentSlot) is NvColorPickerComposeComponent)
        assertEquals(Rgba.pack(37, 99, 235, 255), (cpNode.component as NvColorPickerSnapshot).valueRgba)

        val tpNode = state[scene.id(18)]!!
        assertTrue(compose.componentAtSlot(tpNode.componentSlot) is NvTimePickerComposeComponent)
        assertEquals(52_200, (tpNode.component as NvTimePickerSnapshot).value)

        val stNode = state[scene.id(19)]!!
        assertTrue(compose.componentAtSlot(stNode.componentSlot) is NvStepperComposeComponent)
        assertEquals(4f, (stNode.component as NvStepperSnapshot).value, 0.001f)

        val gpuNode = state[scene.id(20)]!!
        assertTrue(compose.componentAtSlot(gpuNode.componentSlot) is NvGpuSurfaceComposeComponent)
        val gpuSnap = gpuNode.component as NvGpuSurfaceSnapshot
        assertEquals(77, gpuSnap.surfaceId)
        val gpuPx = ByteArray(4 * 4 * 4) { i -> if (i % 4 == 0 || i % 4 == 3) 0xFF.toByte() else 0 }
        assertTrue(
            GpuSurfaceFrameStore.shared().publishCpuFrame(
                1L, 77, 4, 4, 16, GpuSurfaceFrameStore.PIXEL_FORMAT_RGBA8, 1L, gpuPx,
            ),
        )
        val gpuComposeImg = ImageBitmap(40, 40)
        CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(gpuComposeImg), Size(40f, 40f)) {
            NvGpuSurfaceComposeComponent.drawSurfaceFrame(this, GpuSurfaceFrameStore.shared(), 77)
        }
        assertTrue(countNonZeroCompose(gpuComposeImg) > 100)

        val glassNode = state[scene.id(21)]!!
        assertTrue(compose.componentAtSlot(glassNode.componentSlot) is NvGlassComposeComponent)
        val glassSnap = glassNode.component as NvGlassSnapshot
        assertEquals(NvGlassTables.Values.GlassVariant.TINTED, glassSnap.props.variant)
        assertTrue(glassSnap.props.isInteractive)

        val ncNode = state[scene.id(24)]!!
        assertTrue(compose.componentAtSlot(ncNode.componentSlot) is NvNativeComponentComposeComponent)
        assertEquals("StandardPackWidget", (ncNode.component as NvNativeComponentSnapshot).name)

        // 2. Android Views: paint leaves + native widgets (ImageView, EditText, Button, Switch, ProgressBar).
        val host = TestResourceHost()
        host.put(10, SvgPicture.KIND, ByteBuffer.wrap(svgBytes))
        host.put(12, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(chartSpecBytes))
        host.put(13, ImageSource.KIND, imgWire)
        host.put(14, NvSelectTables.Select.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(selectOptBytes))
        host.put(15, NvSegmentedControlTables.SegmentedControl.OPTIONS_RESOURCE_KIND, ByteBuffer.wrap(segOptBytes))
        host.put(16, DrawList.KIND, canvasDrawList.duplicate())

        val context = RuntimeEnvironment.getApplication()
        val renderer = NvSceneRenderer(context, FrameLayout(context), 1f, android)
        renderer.apply(scene.reader(), host)

        val expectedAndroid = listOf(
            2 to Pair(NvSvgAndroidComponent::class.java, 100 to 100),
            5 to Pair(NvGaugeAndroidComponent::class.java, 80 to 80),
            7 to Pair(NvDateTextAndroidComponent::class.java, 140 to 32),
            8 to Pair(NvChartsAndroidComponent::class.java, 200 to 90),
            22 to Pair(NvCanvasAndroidComponent::class.java, 96 to 96),
            23 to Pair(NvShaderAndroidComponent::class.java, 48 to 48),
        )
        for ((idx, spec) in expectedAndroid) {
            val (klass, dims) = spec
            val pv = renderer.viewOf(scene.id(idx)) as NvAndroidPaintView
            assertTrue("Android class for node $idx", klass.isInstance(pv.component()))
            val bmp = drawAndroidBitmap(pv, dims.first, dims.second)
            if (idx == 8) {
                val nonBg = ChartTestFixtures.countPlotPixels(bmp, chartPlot, defaultBgArgb, 0)
                assertTrue("Android Views chart node painted non-background plot pixels ($nonBg)", nonBg > 40)
            } else {
                val px = countNonZeroAndroid(bmp)
                assertTrue("Android Views node $idx (${klass.simpleName}) painted non-empty pixels ($px)", px > 20)
            }
        }
        val iv = renderer.viewOf(scene.id(9)) as ImageView
        assertEquals("Pack image", iv.contentDescription)
        val ivBmp = (iv.drawable as? BitmapDrawable)?.bitmap
        assertNotNull("Android Views ImageView decoded inline PNG", ivBmp)
        assertEquals(imgColor, ivBmp!!.getPixel(1, 1))

        val edit = renderer.viewOf(scene.id(10)) as EditText
        assertEquals("hello pack", edit.text.toString())
        assertEquals("Enter text", edit.hint.toString())

        val btn = renderer.viewOf(scene.id(11)) as Button
        assertEquals("Pack Save", btn.text.toString())

        val sw = renderer.viewOf(scene.id(4)) as Switch
        assertTrue(sw.isChecked)

        val pb = renderer.viewOf(scene.id(6)) as ProgressBar
        assertEquals(600, pb.progress)

        val cb = renderer.viewOf(scene.id(12)) as CheckBox
        assertTrue(cb.isChecked)

        val sb = renderer.viewOf(scene.id(13)) as SeekBar
        assertEquals(4000, sb.progress)

        val sp = renderer.viewOf(scene.id(14)) as Spinner
        assertEquals(0, sp.selectedItemPosition)

        val dpBtn = renderer.viewOf(scene.id(15)) as Button
        assertEquals("2026-12-07", dpBtn.text.toString())

        val segRow = renderer.viewOf(scene.id(16)) as LinearLayout
        assertEquals(2, segRow.childCount)
        assertTrue(segRow.getChildAt(1).isSelected)

        val cpBtn = renderer.viewOf(scene.id(17)) as Button
        assertEquals("#2563eb", cpBtn.contentDescription)

        val tpBtn = renderer.viewOf(scene.id(18)) as Button
        assertEquals("14:30", tpBtn.text.toString())

        val stRow = renderer.viewOf(scene.id(19)) as LinearLayout
        assertEquals(3, stRow.childCount)

        val gpuPv = renderer.viewOf(scene.id(20)) as NvAndroidPaintView
        assertTrue(gpuPv.component() is NvGpuSurfaceAndroidComponent)
        val gpuAndroidBmp = drawAndroidBitmap(gpuPv, 40, 40)
        assertTrue(countNonZeroAndroid(gpuAndroidBmp) > 100)
        GpuSurfaceFrameStore.shared().removeSurface(77)

        val glassView = renderer.viewOf(scene.id(21)) as NvGlassSurfaceView
        assertEquals(NvGlassTables.Values.GlassVariant.TINTED, glassView.currentProps().variant)
        assertTrue(glassView.currentProps().isInteractive)

        assertNotNull("Android Views native-component placeholder mounted", renderer.viewOf(scene.id(24)))

        val wvHost = AndroidWebViewHost(context)
        val vidHost = AndroidVideoHost(context)
        try {
            val fullAndroid = NvStandardAndroidComponents.androidRegistry(webViewHost = wvHost, videoHost = vidHost)
            assertEquals(26, fullAndroid.size())
        } finally {
            wvHost.close()
            vidHost.close()
        }
    }

    @Test
    fun standardPackPaintsNonBackgroundPlotPixelsForAllSevenChartKinds() {
        val kinds = ChartModel.Kind.values()
        val bgRgba = ChartTestFixtures.packRgba(18, 18, 22, 255)
        val s0Rgba = ChartTestFixtures.packRgba(56, 189, 248, 255)
        val s1Rgba = ChartTestFixtures.packRgba(249, 115, 22, 255)
        val bgArgb = Rgba.toArgb(bgRgba)
        val s0Argb = Rgba.toArgb(s0Rgba)
        val palBytes = ChartTestFixtures.palette(bgRgba, s0Rgba, s1Rgba)
        val surfaceArgb = Rgba.toArgb(ChartModel.Palette.decode(palBytes)!!.surface)
        val rawSpecs = kinds.map { ChartTestFixtures.sampleSpec(it) }
        val decoded = rawSpecs.map { ChartModel.Spec.decode(it)!! }

        val scene = TestScene(capacity = 16, frameId = 1L, epoch = 1)
        val chartsTbl = scene.table(NvChartsTables.Chart.KEY, NvChartsTables.Chart.WORDS)
        val host = TestResourceHost()
        host.put(99, NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
        kinds.forEachIndexed { i, kind ->
            val node = 2 + i
            scene.node(node, 1, 0f, i * 100f, 200f, 90f)
            chartsTbl.set(node, NvChartsTables.Chart.SPEC, 10 + i)
                .set(node, NvChartsTables.Chart.PALETTE, 99)
                .set(node, NvChartsTables.Chart.TITLE, kind.name)
            scene.primary(node, 0)
            host.put(10 + i, NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[i]))
        }

        val compose = NvStandardAndroidComponents.composeRegistry()
        val state = NvSceneState()
        NvSceneCapture.capture(scene.reader(), { id ->
            when {
                id == 99 -> NvResource(NvChartsTables.Chart.PALETTE_RESOURCE_KIND, ByteBuffer.wrap(palBytes))
                id - 10 in kinds.indices -> NvResource(NvChartsTables.Chart.SPEC_RESOURCE_KIND, ByteBuffer.wrap(rawSpecs[id - 10]))
                else -> null
            }
        }, state, compose)

        val context = RuntimeEnvironment.getApplication()
        val renderer = NvSceneRenderer(context, FrameLayout(context), 1f, NvStandardAndroidComponents.androidRegistry())
        renderer.apply(scene.reader(), host)

        kinds.forEachIndexed { i, kind ->
            val plot = ChartLayout.computePlotRect(decoded[i], 200f, 90f, 1f)
            // Android Views
            val pv = renderer.viewOf(scene.id(2 + i)) as NvAndroidPaintView
            val bmp = drawAndroidBitmap(pv, 200, 90)
            assertEquals(bgArgb, bmp.getPixel(10, 2))
            val androidNonBg = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, 0)
            val (expectedS0, tol) = when (kind) {
                ChartModel.Kind.TREEMAP -> ChartTestFixtures.blendOver(surfaceArgb, s0Argb, 0.22f) to 2
                ChartModel.Kind.HEATMAP -> ChartTestFixtures.blendOver(bgArgb, s0Argb, 0.28f) to 2
                else -> s0Argb to 0
            }
            val androidS0 = ChartTestFixtures.countPlotPixels(bmp, plot, bgArgb, expectedS0, tol)
            assertTrue("Android $kind non-bg plot pixels ($androidNonBg)", androidNonBg > 40)
            assertTrue("Android $kind series0 pixels ($androidS0)", androidS0 > 20)

            // Jetpack Compose
            val node = state[scene.id(2 + i)]!!
            val comp = compose.componentAtSlot(node.componentSlot) as NvComposePaintComponent
            val img = ImageBitmap(200, 90)
            val painter = comp.createPainter()
            CanvasDrawScope().draw(Density(1f), LayoutDirection.Ltr, Canvas(img), Size(200f, 90f)) {
                painter.draw(this, node.component!!)
            }
            assertEquals(bgArgb, img.toPixelMap()[10, 2].toArgb())
            val composeNonBg = countNonBgComposePlot(img, plot, bgArgb)
            assertTrue("Compose $kind non-bg plot pixels ($composeNonBg)", composeNonBg > 40)
        }
    }
}
