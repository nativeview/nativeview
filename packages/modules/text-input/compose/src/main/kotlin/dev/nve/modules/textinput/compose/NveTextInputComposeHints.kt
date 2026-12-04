package dev.nve.modules.textinput.compose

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
import dev.nve.modules.textinput.NveTextInputHints
import dev.nve.modules.textinput.generated.NveTextInputValues.AutofillHint
import dev.nve.modules.textinput.generated.NveTextInputValues.InputKind
import dev.nve.modules.textinput.generated.NveTextInputValues.InputMode
import java.text.BreakIterator

/**
 * Canonical Jetpack Compose 1.8 autofill (`ContentType` / `ContentDataType.None`), `KeyboardOptions`
 * (`InputMode` -> `InputKind` fallback + `secure` numeric-password precedence), and grapheme-safe
 * `maxLength` helpers driven by generated [dev.nve.modules.textinput.generated.NveTextInputValues]
 * constants and shared [NveTextInputHints].
 */
object NveTextInputComposeHints {
    /** Maps all 16 generated [AutofillHint] values to Compose 1.8 [ContentType] (`null` for `OFF` or absent). */
    fun contentType(autofillHint: Int?): ContentType? = when (autofillHint) {
        AutofillHint.NAME -> ContentType.PersonFullName
        AutofillHint.GIVEN_NAME -> ContentType.PersonFirstName
        AutofillHint.FAMILY_NAME -> ContentType.PersonLastName
        AutofillHint.EMAIL -> ContentType.EmailAddress
        AutofillHint.USERNAME -> ContentType.Username
        AutofillHint.CURRENT_PASSWORD -> ContentType.Password
        AutofillHint.NEW_PASSWORD -> ContentType.NewPassword
        AutofillHint.ONE_TIME_CODE -> ContentType.SmsOtpCode
        AutofillHint.TEL -> ContentType.PhoneNumber
        AutofillHint.STREET_ADDRESS -> ContentType.AddressStreet
        AutofillHint.POSTAL_CODE -> ContentType.PostalCode
        AutofillHint.COUNTRY -> ContentType.AddressCountry
        AutofillHint.CC_NUMBER -> ContentType.CreditCardNumber
        AutofillHint.CC_EXP -> ContentType.CreditCardExpirationDate
        AutofillHint.CC_CSC -> ContentType.CreditCardSecurityCode
        else -> null
    }

    /**
     * Applies Compose 1.8 autofill semantics: `null` (unspecified) leaves platform defaults untouched,
     * `AutofillHint.OFF` explicitly suppresses autofill via `ContentDataType.None`, and hints 1..15
     * set the matching `ContentType`.
     */
    fun Modifier.applyAutofillSemantics(autofillHint: Int?): Modifier {
        if (autofillHint == null) return this
        if (autofillHint == AutofillHint.OFF) {
            return semantics { contentDataType = ContentDataType.None }
        }
        val ct = contentType(autofillHint) ?: return this
        return semantics { contentType = ct }
    }

    /** Resolves Compose [KeyboardOptions] from `inputMode`, `inputKind`, `autofill`, `secure`, and `multiline`. */
    fun keyboardOptions(input: NveTextInputSnapshot): KeyboardOptions {
        val mode = NveTextInputHints.effectiveInputMode(input.inputMode, input.inputKind)
        val secure = NveTextInputHints.isSecure(input.secure, input.inputKind)

        val keyboardType = if (secure) {
            when (mode) {
                InputMode.NUMERIC, InputMode.DECIMAL, InputMode.TEL -> KeyboardType.NumberPassword
                else -> KeyboardType.Password
            }
        } else {
            when (mode) {
                InputMode.EMAIL -> KeyboardType.Email
                InputMode.TEL -> KeyboardType.Phone
                InputMode.URL -> KeyboardType.Uri
                InputMode.NUMERIC -> KeyboardType.Number
                InputMode.DECIMAL -> KeyboardType.Decimal
                else -> KeyboardType.Text
            }
        }

        val imeAction = when {
            input.multiline -> ImeAction.Default
            mode == InputMode.SEARCH || input.inputKind == InputKind.SEARCH -> ImeAction.Search
            else -> ImeAction.Done
        }

        val capitalization = when (input.autofill) {
            AutofillHint.NAME,
            AutofillHint.GIVEN_NAME,
            AutofillHint.FAMILY_NAME,
            AutofillHint.STREET_ADDRESS,
            AutofillHint.COUNTRY,
            -> if (secure) KeyboardCapitalization.None else KeyboardCapitalization.Words
            AutofillHint.EMAIL,
            AutofillHint.USERNAME,
            AutofillHint.CURRENT_PASSWORD,
            AutofillHint.NEW_PASSWORD,
            AutofillHint.ONE_TIME_CODE,
            AutofillHint.TEL,
            AutofillHint.POSTAL_CODE,
            AutofillHint.CC_NUMBER,
            AutofillHint.CC_EXP,
            AutofillHint.CC_CSC,
            -> KeyboardCapitalization.None
            else -> when {
                secure ||
                    mode == InputMode.EMAIL ||
                    mode == InputMode.URL ||
                    mode == InputMode.TEL ||
                    mode == InputMode.NUMERIC ||
                    mode == InputMode.DECIMAL -> KeyboardCapitalization.None
                else -> KeyboardCapitalization.Sentences
            }
        }

        val autoCorrect = !secure &&
            mode != InputMode.EMAIL &&
            mode != InputMode.URL &&
            mode != InputMode.TEL &&
            mode != InputMode.NUMERIC &&
            mode != InputMode.DECIMAL &&
            input.autofill != AutofillHint.EMAIL &&
            input.autofill != AutofillHint.USERNAME &&
            input.autofill != AutofillHint.CURRENT_PASSWORD &&
            input.autofill != AutofillHint.NEW_PASSWORD &&
            input.autofill != AutofillHint.ONE_TIME_CODE &&
            input.autofill != AutofillHint.POSTAL_CODE &&
            input.autofill != AutofillHint.CC_NUMBER &&
            input.autofill != AutofillHint.CC_EXP &&
            input.autofill != AutofillHint.CC_CSC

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
