package dev.nve.compose

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.contentDataType
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import dev.nve.host.generated.NveTables
import java.text.BreakIterator

/**
 * Canonical Jetpack Compose 1.8 autofill (`ContentType` / `ContentDataType.None`), `KeyboardOptions`
 * (`InputMode` -> `InputKind` fallback + `secure` numeric-password precedence), and grapheme-safe
 * `maxLength` helpers driven directly by generated `NveTables.Values.*` integer enums.
 */
internal object NveTextInputHints {
    /** Maps all 16 generated `NveTables.Values.AutofillHint.*` values to Compose 1.8 [ContentType] (`null` for `OFF` or absent). */
    fun contentType(autofillHint: Int?): ContentType? = when (autofillHint) {
        NveTables.Values.AutofillHint.NAME -> ContentType.PersonFullName
        NveTables.Values.AutofillHint.GIVEN_NAME -> ContentType.PersonFirstName
        NveTables.Values.AutofillHint.FAMILY_NAME -> ContentType.PersonLastName
        NveTables.Values.AutofillHint.EMAIL -> ContentType.EmailAddress
        NveTables.Values.AutofillHint.USERNAME -> ContentType.Username
        NveTables.Values.AutofillHint.CURRENT_PASSWORD -> ContentType.Password
        NveTables.Values.AutofillHint.NEW_PASSWORD -> ContentType.NewPassword
        NveTables.Values.AutofillHint.ONE_TIME_CODE -> ContentType.SmsOtpCode
        NveTables.Values.AutofillHint.TEL -> ContentType.PhoneNumber
        NveTables.Values.AutofillHint.STREET_ADDRESS -> ContentType.AddressStreet
        NveTables.Values.AutofillHint.POSTAL_CODE -> ContentType.PostalCode
        NveTables.Values.AutofillHint.COUNTRY -> ContentType.AddressCountry
        NveTables.Values.AutofillHint.CC_NUMBER -> ContentType.CreditCardNumber
        NveTables.Values.AutofillHint.CC_EXP -> ContentType.CreditCardExpirationDate
        NveTables.Values.AutofillHint.CC_CSC -> ContentType.CreditCardSecurityCode
        else -> null
    }

    /**
     * Applies Compose 1.8 autofill semantics: `null` (unspecified) leaves platform defaults untouched,
     * `AutofillHint.OFF` explicitly suppresses autofill via `ContentDataType.None`, and hints 1..15
     * set the matching `ContentType`.
     */
    fun Modifier.applyAutofillSemantics(autofillHint: Int?): Modifier {
        if (autofillHint == null) return this
        if (autofillHint == NveTables.Values.AutofillHint.OFF) {
            return semantics { contentDataType = ContentDataType.None }
        }
        val ct = contentType(autofillHint) ?: return this
        return semantics { contentType = ct }
    }

    /** Resolves effective `InputMode` (`inputMode` wins when non-`TEXT`, else falls back to `inputKind`). */
    fun effectiveInputMode(inputMode: Int, inputKind: Int): Int {
        if (inputMode != NveTables.Values.InputMode.TEXT) return inputMode
        return when (inputKind) {
            NveTables.Values.InputKind.EMAIL -> NveTables.Values.InputMode.EMAIL
            NveTables.Values.InputKind.TEL -> NveTables.Values.InputMode.TEL
            NveTables.Values.InputKind.URL -> NveTables.Values.InputMode.URL
            NveTables.Values.InputKind.NUMBER -> NveTables.Values.InputMode.DECIMAL
            NveTables.Values.InputKind.SEARCH -> NveTables.Values.InputMode.SEARCH
            else -> NveTables.Values.InputMode.TEXT
        }
    }

    /** Resolves Compose [KeyboardOptions] from `inputMode`, `inputKind`, `autofill`, `secure`, and `multiline`. */
    fun keyboardOptions(input: NveInput): KeyboardOptions {
        val mode = effectiveInputMode(input.inputMode, input.inputKind)
        val secure = input.secure || input.inputKind == NveTables.Values.InputKind.PASSWORD

        val keyboardType = if (secure) {
            when (mode) {
                NveTables.Values.InputMode.NUMERIC,
                NveTables.Values.InputMode.DECIMAL,
                NveTables.Values.InputMode.TEL,
                -> KeyboardType.NumberPassword
                else -> KeyboardType.Password
            }
        } else {
            when (mode) {
                NveTables.Values.InputMode.EMAIL -> KeyboardType.Email
                NveTables.Values.InputMode.TEL -> KeyboardType.Phone
                NveTables.Values.InputMode.URL -> KeyboardType.Uri
                NveTables.Values.InputMode.NUMERIC -> KeyboardType.Number
                NveTables.Values.InputMode.DECIMAL -> KeyboardType.Decimal
                NveTables.Values.InputMode.SEARCH -> KeyboardType.Text
                else -> KeyboardType.Text
            }
        }

        val imeAction = when {
            input.multiline -> ImeAction.Default
            mode == NveTables.Values.InputMode.SEARCH || input.inputKind == NveTables.Values.InputKind.SEARCH -> ImeAction.Search
            else -> ImeAction.Done
        }

        val capitalization = when (input.autofill) {
            NveTables.Values.AutofillHint.NAME,
            NveTables.Values.AutofillHint.GIVEN_NAME,
            NveTables.Values.AutofillHint.FAMILY_NAME,
            NveTables.Values.AutofillHint.STREET_ADDRESS,
            NveTables.Values.AutofillHint.COUNTRY,
            -> if (secure) KeyboardCapitalization.None else KeyboardCapitalization.Words
            NveTables.Values.AutofillHint.EMAIL,
            NveTables.Values.AutofillHint.USERNAME,
            NveTables.Values.AutofillHint.CURRENT_PASSWORD,
            NveTables.Values.AutofillHint.NEW_PASSWORD,
            NveTables.Values.AutofillHint.ONE_TIME_CODE,
            NveTables.Values.AutofillHint.TEL,
            NveTables.Values.AutofillHint.POSTAL_CODE,
            NveTables.Values.AutofillHint.CC_NUMBER,
            NveTables.Values.AutofillHint.CC_EXP,
            NveTables.Values.AutofillHint.CC_CSC,
            -> KeyboardCapitalization.None
            else -> when {
                secure ||
                    mode == NveTables.Values.InputMode.EMAIL ||
                    mode == NveTables.Values.InputMode.URL ||
                    mode == NveTables.Values.InputMode.TEL ||
                    mode == NveTables.Values.InputMode.NUMERIC ||
                    mode == NveTables.Values.InputMode.DECIMAL -> KeyboardCapitalization.None
                else -> KeyboardCapitalization.Sentences
            }
        }

        val autoCorrect = !secure &&
            mode != NveTables.Values.InputMode.EMAIL &&
            mode != NveTables.Values.InputMode.URL &&
            mode != NveTables.Values.InputMode.TEL &&
            mode != NveTables.Values.InputMode.NUMERIC &&
            mode != NveTables.Values.InputMode.DECIMAL &&
            input.autofill != NveTables.Values.AutofillHint.EMAIL &&
            input.autofill != NveTables.Values.AutofillHint.USERNAME &&
            input.autofill != NveTables.Values.AutofillHint.CURRENT_PASSWORD &&
            input.autofill != NveTables.Values.AutofillHint.NEW_PASSWORD &&
            input.autofill != NveTables.Values.AutofillHint.ONE_TIME_CODE &&
            input.autofill != NveTables.Values.AutofillHint.POSTAL_CODE &&
            input.autofill != NveTables.Values.AutofillHint.CC_NUMBER &&
            input.autofill != NveTables.Values.AutofillHint.CC_EXP &&
            input.autofill != NveTables.Values.AutofillHint.CC_CSC

        return KeyboardOptions(
            capitalization = capitalization,
            autoCorrectEnabled = autoCorrect,
            keyboardType = keyboardType,
            imeAction = imeAction,
        )
    }

    /** Clamps [text] to at most [maxLength] Unicode grapheme clusters (`maxLength <= 0` means unlimited). */
    fun clampMaxLength(text: String, maxLength: Int): String {
        if (maxLength <= 0 || text.length <= maxLength) return text
        val iter = BreakIterator.getCharacterInstance()
        iter.setText(text)
        var count = 0
        var end = iter.first()
        while (count < maxLength) {
            val next = iter.next()
            if (next == BreakIterator.DONE) return text
            end = next
            count++
        }
        return text.substring(0, end)
    }
}
