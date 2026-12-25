import {type Language} from './languages'
import {LANGUAGES_PART_1} from './languagesDataPart1'
import {LANGUAGES_PART_2} from './languagesDataPart2'

// Pre-generated list using Intl.DisplayNames to localize the language name.
export const LANGUAGES: Language[] = [
  ...LANGUAGES_PART_1,
  ...LANGUAGES_PART_2,
]

export const LANGUAGES_MAP_CODE2 = Object.fromEntries(
  LANGUAGES.map(lang => [lang.code2, lang]),
)

export const LANGUAGES_MAP_CODE3 = Object.fromEntries(
  LANGUAGES.map(lang => [lang.code3, lang]),
)
// some additional manual mappings (not clear if these should be in the "official" mappings)
if (LANGUAGES_MAP_CODE2.fa) {
  LANGUAGES_MAP_CODE3.pes = LANGUAGES_MAP_CODE2.fa
}
