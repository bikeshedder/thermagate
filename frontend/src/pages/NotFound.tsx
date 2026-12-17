import { Button, EmptyState, PageContent } from "@kiesel-ui/kiesel";
import { useLocation } from "@solidjs/router";
import { House as HouseIcon, MapPinOff as MapPinOffIcon } from "lucide";
import { t } from "../i18n";

export function NotFound() {
  const location = useLocation();
  return (
    <PageContent>
      <EmptyState
        icon={MapPinOffIcon}
        title={t("app.notFound.title")}
        description={t("app.notFound.description", { path: location.pathname })}
        action={
          <Button.Link href="/heat-pump" icon={HouseIcon}>
            {t("app.notFound.home")}
          </Button.Link>
        }
      />
    </PageContent>
  );
}
