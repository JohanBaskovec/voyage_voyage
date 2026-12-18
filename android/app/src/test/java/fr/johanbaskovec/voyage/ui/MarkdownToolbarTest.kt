package fr.johanbaskovec.voyage.ui

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Test

class MarkdownToolbarTest {
    @Test
    fun wrapSelection() {
        val v = TextFieldValue("un beau jour", TextRange(3, 7)).wrap("**", "x")
        assertEquals("un **beau** jour", v.text)
        assertEquals(TextRange(5, 9), v.selection)
    }

    @Test
    fun wrapWithoutSelectionInsertsExample() {
        val v = TextFieldValue("Salut ", TextRange(6)).wrap("*", "italique")
        assertEquals("Salut *italique*", v.text)
        assertEquals(TextRange(7, 15), v.selection)
    }

    @Test
    fun prefixLines() {
        val v = TextFieldValue("intro\npain\nfromage", TextRange(8, 14)).prefixLines("- ")
        assertEquals("intro\n- pain\n- fromage", v.text)
        val first = TextFieldValue("titre", TextRange(0)).prefixLines("## ")
        assertEquals("## titre", first.text)
        // Sélection se terminant sur un saut de ligne (triple-clic Android) : ne préfixe pas la ligne suivante.
        val trailingNewline = TextFieldValue("ligne1\nligne2", TextRange(0, 7)).prefixLines("> ")
        assertEquals("> ligne1\nligne2", trailingNewline.text)
        // Chaîne vide.
        val empty = TextFieldValue("", TextRange(0)).prefixLines("- ")
        assertEquals("- ", empty.text)
    }

    @Test
    fun link() {
        val v = TextFieldValue("voir OSM", TextRange(5, 8)).link()
        assertEquals("voir [OSM](https://)", v.text)
        assertEquals(TextRange(19), v.selection)
        val empty = TextFieldValue("", TextRange(0)).link()
        assertEquals("[texte du lien](https://)", empty.text)
        val reversed = TextFieldValue("voir OSM", TextRange(8, 5)).link()
        assertEquals("voir [OSM](https://)", reversed.text)
    }
}
