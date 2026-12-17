import type { IconNode } from "lucide";
import { type CatalogParam, type EnumVariant, localized, variantsOf } from "../contexts/catalog";
import { language } from "../i18n";
import { ENUM_ICONS } from "./enumIcons";

/** A variant's icon, if the catalog gives it one */
export function variantIcon(variant: EnumVariant | undefined): IconNode | undefined {
  return variant?.icon ? ENUM_ICONS[variant.icon] : undefined;
}

/** A variant's description in the current language */
export function variantDescription(variant: EnumVariant | undefined): string | undefined {
  return variant?.description ? localized(variant.description, language()) : undefined;
}

/** A variant as an option of a Select or RadioGroup: label, description and icon */
export function variantOption(variant: EnumVariant): { value: string; label: string; description?: string; icon?: IconNode } {
  return { value: variant.code, label: localized(variant.label, language()), description: variantDescription(variant), icon: variantIcon(variant) };
}

/** An enum param's variant by its code */
export function variantOf(param: CatalogParam | undefined, code: string | undefined): EnumVariant | undefined {
  return code === undefined ? undefined : variantsOf(param).find((v) => v.code === code);
}
