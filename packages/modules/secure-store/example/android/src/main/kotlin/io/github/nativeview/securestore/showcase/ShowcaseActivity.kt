package io.github.nativeview.securestore.showcase

import android.app.Activity
import android.graphics.Typeface
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.ViewGroup
import android.widget.Button
import android.widget.EditText
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView

/**
 * Pure Android SDK (`android.app.Activity`) showcase for `AndroidSecureStoreHost`: driver switcher
 * (`AndroidKeyStore` hardware vs injectable `EphemeralAesKeyProvider` AES-256-GCM), preset secret
 * buttons, `Set`/`Get`/`Exists`/`Delete` with UTF-8 + hex readback and live entry count, strict
 * `ModStatus.INVALID_ARG` validation probes, and a bounded operation log.
 */
class ShowcaseActivity : Activity() {
    internal lateinit var model: ShowcaseModel
        private set

    internal lateinit var driverView: TextView
        private set
    internal lateinit var statusView: TextView
        private set
    internal lateinit var errorView: TextView
        private set
    internal lateinit var entryCountView: TextView
        private set
    internal lateinit var serviceInput: EditText
        private set
    internal lateinit var accountInput: EditText
        private set
    internal lateinit var secretInput: EditText
        private set
    internal lateinit var readbackView: TextView
        private set
    internal lateinit var revealButton: Button
        private set
    internal lateinit var logView: TextView
        private set

    private var updatingSecretInput = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        model = ShowcaseModel(this)

        setContentView(buildUi())
        applyPreset(SecretPreset.API_TOKEN)
        render()
    }

    override fun onDestroy() {
        if (!isChangingConfigurations && ::secretInput.isInitialized) {
            updatingSecretInput = true
            try {
                secretInput.text.clear()
            } finally {
                updatingSecretInput = false
            }
        }
        if (::model.isInitialized) {
            if (!isChangingConfigurations) {
                model.clearEphemeralStore()
            } else {
                model.clearSensitiveBuffers()
            }
        }
        super.onDestroy()
    }

    private fun buildUi(): ScrollView {
        val scroll = ScrollView(this)
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val pad = dp(16)
            setPadding(pad, pad, pad, pad)
        }

        root.addView(sectionTitle("Secure Store Android Showcase", 20f))

        driverView = TextView(this).apply {
            tag = TAG_DRIVER
            setPadding(0, dp(4), 0, dp(2))
        }
        root.addView(driverView)

        root.addView(buttonRow(
            listOf(
                "AndroidKeyStore" to TAG_BTN_DRIVER_KEYSTORE,
                "Ephemeral AES-256-GCM" to TAG_BTN_DRIVER_EPHEMERAL,
            ),
        ) { tag ->
            when (tag) {
                TAG_BTN_DRIVER_KEYSTORE -> model.switchDriver(DriverMode.ANDROID_KEYSTORE)
                TAG_BTN_DRIVER_EPHEMERAL -> model.switchDriver(DriverMode.EPHEMERAL_AES_GCM)
            }
            render()
        })

        statusView = TextView(this).apply {
            tag = TAG_STATUS
            setPadding(0, dp(4), 0, dp(2))
        }
        root.addView(statusView)

        errorView = TextView(this).apply {
            tag = TAG_ERROR
            setPadding(0, 0, 0, dp(2))
        }
        root.addView(errorView)

        entryCountView = TextView(this).apply {
            tag = TAG_ENTRY_COUNT
            setPadding(0, 0, 0, dp(8))
        }
        root.addView(entryCountView)

        // 1. Secret Presets
        root.addView(sectionTitle("1. Secret Presets", 16f))
        root.addView(buttonRow(
            SecretPreset.entries.map { it.label to "btn_preset_${it.name.lowercase()}" },
        ) { tag ->
            val preset = SecretPreset.entries.first { "btn_preset_${it.name.lowercase()}" == tag }
            applyPreset(preset)
            render()
        })

        // 2. Credential Inputs & Operations
        root.addView(sectionTitle("2. Vault Operations (AndroidSecureStoreHost)", 16f))
        serviceInput = EditText(this).apply {
            tag = TAG_INPUT_SERVICE
            hint = "Service identifier"
        }
        root.addView(serviceInput)

        accountInput = EditText(this).apply {
            tag = TAG_INPUT_ACCOUNT
            hint = "Account identifier"
        }
        root.addView(accountInput)

        secretInput = EditText(this).apply {
            tag = TAG_INPUT_SECRET
            hint = "Secret UTF-8 payload"
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(s: Editable?) {
                    if (!updatingSecretInput) {
                        model.clearBinaryOverride()
                    }
                }
            })
        }
        root.addView(secretInput)

        root.addView(buttonRow(
            listOf(
                "Set" to TAG_BTN_SET,
                "Get" to TAG_BTN_GET,
                "Exists" to TAG_BTN_EXISTS,
                "Delete" to TAG_BTN_DELETE,
            ),
        ) { tag ->
            val service = serviceInput.text.toString()
            val account = accountInput.text.toString()
            when (tag) {
                TAG_BTN_SET -> model.setSecret(service, account, secretInput.text.toString())
                TAG_BTN_GET -> model.getSecret(service, account)
                TAG_BTN_EXISTS -> model.checkExists(service, account)
                TAG_BTN_DELETE -> model.deleteSecret(service, account)
            }
            render()
        })

        revealButton = Button(this).apply {
            tag = TAG_BTN_TOGGLE_REVEAL
            text = "Reveal Secret"
            setOnClickListener {
                model.toggleSecretVisibility()
                render()
            }
        }
        root.addView(revealButton)

        readbackView = monospaceBlock(TAG_READBACK)
        root.addView(readbackView)

        // 3. Validation Probes
        root.addView(sectionTitle("3. Validation Probes (Host Key Rules & Showcase UI Bounds)", 16f))
        root.addView(buttonRow(
            ValidationProbe.entries.map { it.label to "btn_probe_${it.name.lowercase()}" },
        ) { tag ->
            val probe = ValidationProbe.entries.first { "btn_probe_${it.name.lowercase()}" == tag }
            model.runValidationProbe(probe)
            render()
        })

        // 4. Operation Log
        root.addView(sectionTitle("4. Operation Log", 16f))
        val clearBtn = Button(this).apply {
            tag = TAG_BTN_CLEAR_LOG
            text = "Clear Log"
            setOnClickListener {
                model.clearLogs()
                render()
            }
        }
        root.addView(clearBtn)

        logView = monospaceBlock(TAG_LOG)
        root.addView(logView)

        scroll.addView(root)
        return scroll
    }

    private fun applyPreset(preset: SecretPreset) {
        model.selectPreset(preset)
        serviceInput.setText(preset.service)
        accountInput.setText(preset.account)
        updatingSecretInput = true
        try {
            secretInput.setText(
                preset.utf8Text ?: "[binary: ${ShowcaseModel.formatHex(preset.payloadBytes())}]",
            )
        } finally {
            updatingSecretInput = false
        }
    }

    internal fun render() {
        driverView.text = "Driver: ${model.driverMode.label}"
        statusView.text = "Status: ${model.statusText}"
        errorView.text = model.lastError?.let { "Error: $it" } ?: "Error: none"
        entryCountView.text = "Encrypted entries: ${model.entryCount()}"

        val existsLabel = model.lastExistsResult?.toString() ?: "n/a"
        val sizeLabel = model.lastReadBytes?.size?.let { "$it B" } ?: "0 B"
        revealButton.text = if (model.isSecretRevealed) "Mask Secret" else "Reveal Secret"
        val desiredInputType = if (model.isSecretRevealed) {
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
        } else {
            InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        if (secretInput.inputType != desiredInputType) {
            updatingSecretInput = true
            try {
                secretInput.inputType = desiredInputType
            } finally {
                updatingSecretInput = false
            }
        }
        readbackView.text = buildString {
            append("Exists: ").append(existsLabel).append(" (").append(sizeLabel).append(")\n")
            append("UTF-8:  ").append(model.formattedUtf8Readback()).append('\n')
            append("Hex:    ").append(model.formattedHexReadback())
        }

        val logs = model.logs
        logView.text = if (logs.isEmpty()) {
            "(log empty)"
        } else {
            logs.joinToString("\n") { entry ->
                val prefix = if (entry.isError) "[ERR]" else "[OK]"
                "#${entry.id} $prefix ${entry.message}"
            }
        }
    }

    private fun sectionTitle(text: String, sizeSp: Float): TextView = TextView(this).apply {
        this.text = text
        textSize = sizeSp
        setTypeface(typeface, Typeface.BOLD)
        setPadding(0, dp(12), 0, dp(4))
    }

    private fun monospaceBlock(viewTag: String): TextView = TextView(this).apply {
        tag = viewTag
        typeface = Typeface.MONOSPACE
        textSize = 12f
        setPadding(dp(8), dp(6), dp(8), dp(6))
    }

    private fun buttonRow(
        buttons: List<Pair<String, String>>,
        onClick: (String) -> Unit,
    ): HorizontalScrollView {
        val hScroll = HorizontalScrollView(this).apply {
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT,
            )
        }
        val row = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
        }
        for ((label, viewTag) in buttons) {
            val btn = Button(this).apply {
                text = label
                tag = viewTag
                setOnClickListener { onClick(viewTag) }
            }
            row.addView(btn)
        }
        hScroll.addView(row)
        return hScroll
    }

    private fun dp(value: Int): Int = Math.round(value * resources.displayMetrics.density)

    companion object {
        const val TAG_DRIVER = "ss_driver"
        const val TAG_STATUS = "ss_status"
        const val TAG_ERROR = "ss_error"
        const val TAG_ENTRY_COUNT = "ss_entry_count"
        const val TAG_INPUT_SERVICE = "ss_input_service"
        const val TAG_INPUT_ACCOUNT = "ss_input_account"
        const val TAG_INPUT_SECRET = "ss_input_secret"
        const val TAG_READBACK = "ss_readback"
        const val TAG_LOG = "ss_log"

        const val TAG_BTN_DRIVER_KEYSTORE = "btn_driver_keystore"
        const val TAG_BTN_DRIVER_EPHEMERAL = "btn_driver_ephemeral"
        const val TAG_BTN_SET = "btn_set"
        const val TAG_BTN_GET = "btn_get"
        const val TAG_BTN_EXISTS = "btn_exists"
        const val TAG_BTN_DELETE = "btn_delete"
        const val TAG_BTN_TOGGLE_REVEAL = "btn_toggle_reveal"
        const val TAG_BTN_CLEAR_LOG = "btn_clear_log"
    }
}
