package io.github.nativeview.showcase

import android.content.Context
import android.content.res.Configuration
import android.graphics.Color

/** Light/dark color set shared by the module example apps. */
data class ShowcaseTheme(
    val isDark: Boolean,
    val rootBg: Int,
    val cardBg: Int,
    val cardBorder: Int,
    val primaryText: Int,
    val secondaryText: Int,
    val hintText: Int,
    val inputBg: Int,
    val inputBorder: Int,
    val buttonBg: Int,
    val buttonText: Int,
    val buttonSelectedBg: Int,
    val buttonSelectedText: Int,
    val buttonDisabledBg: Int,
    val buttonDisabledText: Int,
) {
    companion object {
        val Light = ShowcaseTheme(
            isDark = false,
            rootBg = Color.parseColor("#F5F7FB"),
            cardBg = Color.parseColor("#FFFFFF"),
            cardBorder = Color.parseColor("#D6DCE8"),
            primaryText = Color.parseColor("#111827"),
            secondaryText = Color.parseColor("#4B5563"),
            hintText = Color.parseColor("#6B7280"),
            inputBg = Color.parseColor("#F9FAFB"),
            inputBorder = Color.parseColor("#CBD5E1"),
            buttonBg = Color.parseColor("#E2E8F0"),
            buttonText = Color.parseColor("#0F172A"),
            buttonSelectedBg = Color.parseColor("#0284C7"),
            buttonSelectedText = Color.parseColor("#FFFFFF"),
            buttonDisabledBg = Color.parseColor("#F1F5F9"),
            buttonDisabledText = Color.parseColor("#94A3B8"),
        )

        val Dark = ShowcaseTheme(
            isDark = true,
            rootBg = Color.parseColor("#0F172A"),
            cardBg = Color.parseColor("#1E293B"),
            cardBorder = Color.parseColor("#334155"),
            primaryText = Color.parseColor("#F8FAFC"),
            secondaryText = Color.parseColor("#CBD5E1"),
            hintText = Color.parseColor("#94A3B8"),
            inputBg = Color.parseColor("#0F172A"),
            inputBorder = Color.parseColor("#475569"),
            buttonBg = Color.parseColor("#334155"),
            buttonText = Color.parseColor("#F8FAFC"),
            buttonSelectedBg = Color.parseColor("#38BDF8"),
            buttonSelectedText = Color.parseColor("#0F172A"),
            buttonDisabledBg = Color.parseColor("#1E293B"),
            buttonDisabledText = Color.parseColor("#64748B"),
        )

        /** [Dark] when [context] runs in night mode, else [Light]. */
        fun of(context: Context): ShowcaseTheme {
            val night = context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
            return if (night == Configuration.UI_MODE_NIGHT_YES) Dark else Light
        }
    }
}
