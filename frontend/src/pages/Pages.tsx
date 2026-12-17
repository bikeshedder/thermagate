import { Block, Code, CountBadge, EmptyState, List, ListItem, ObjectHeader, PageContent, Trans } from "@kiesel-ui/kiesel";
import { useLocation, useNavigate } from "@solidjs/router";
import { FileQuestion as FileQuestionIcon, House as HouseIcon } from "lucide";
import { For, Show, createEffect, createMemo } from "solid-js";
import { CopView } from "../components/CopView";
import { DateSpanView } from "../components/DateSpanView";
import { SpecialView } from "../components/SpecialView";
import { TimeProgramView } from "../components/TimeProgramView";
import { paramOfAnchor, pointAt, takeJump } from "../components/JumpPalette";
import { ParamTable } from "../components/ParamTable";
import { useMixersReady, useSectionPages } from "../contexts/mixers";
import { useSocket } from "../contexts/socket";
import { t } from "../i18n";
import { pageIcon, pageName } from "../names";
import { sectionName } from "../sectionName";
import { HEAT_PUMP, pageHref, parentPath, parseLocation } from "../sections";

/**
 * A page of a device's menus – the heat pump's at /heat-pump/…, mixer k's at
 * /mixer-k/…: its sub pages, then its params
 */
export function Pages() {
  const navigate = useNavigate();
  const location = useLocation();
  const sectionPages = useSectionPages();
  const ready = useMixersReady();
  const at = createMemo(() => parseLocation(location.pathname) ?? { section: HEAT_PUMP, path: "" });
  const path = () => at().path;
  const pages = createMemo(() => sectionPages(at().section));
  const page = createMemo(() => pages().find((p) => p.path === path()));
  const subPages = createMemo(() => pages().filter((p) => p.path !== "" && p.path !== path() && parentPath(p.path) === path()));
  const { socket, connected } = useSocket();
  // the gateway reads the page's params whose value isn't recent – on opening the page and after a reconnect
  createEffect(
    () => (connected() ? page()?.params : undefined),
    (pageParams) => {
      if (pageParams?.length) socket.emit("read", { params: pageParams });
    },
  );
  // a jump to a param (#param-hg1.outside_temp, from the jump palette): its row, once the page is drawn – once per jump
  createEffect(
    () => (page() ? { anchor: decodeURIComponent(location.hash.slice(1)), state: location.state } : undefined),
    (target) => {
      const key = target && paramOfAnchor(target.anchor);
      if (!key || !takeJump((target.state as { jump?: unknown } | undefined)?.jump)) return;
      requestAnimationFrame(() => pointAt(key));
    },
  );

  return (
    <>
      <ObjectHeader
        icon={path() === "" ? HouseIcon : pageIcon(path())}
        type={sectionName(at().section)}
        title={path() === "" ? t("pages.overview") : pageName(path())}
      />
      <PageContent>
        <Show
          when={page() || !ready()}
          fallback={
            <EmptyState
              icon={FileQuestionIcon}
              title={t("pages.notFound.title")}
              description={<Trans id="pages.notFound.description" markup={{ path: () => <Code>{location.pathname}</Code> }} />}
            />
          }
        >
          <Show when={page()}>
          {(current) => (
            <>
              <Show when={path() !== "" && subPages().length > 0}>
                <Block title={t("pages.subPages")} level={2}>
                  <List label={t("pages.subPages")} variant="inset">
                    <For each={subPages()} keyed={(sub) => sub.path}>
                      {(sub) => (
                        <ListItem
                          title={pageName(sub().path)}
                          icon={pageIcon(sub().path)}
                          trailing={<Show when={sub().params?.length}>{(n) => <CountBadge count={n()} />}</Show>}
                          href={pageHref(at().section, sub().path)}
                          onClick={() => navigate(pageHref(at().section, sub().path))}
                        />
                      )}
                    </For>
                  </List>
                </Block>
              </Show>
              <Show when={current().view === "cop"}>
                <CopView device={current().params?.[0]?.device ?? "hg1"} />
              </Show>
              <Show when={current().view === "timeProgram"}>
                <TimeProgramView page={current()} />
              </Show>
              <Show when={current().view === "special"}>
                <SpecialView page={current()} />
              </Show>
              <Show when={current().view === "dateSpan"}>
                <DateSpanView page={current()} />
              </Show>
              <Show when={!current().view && current().params?.length}>
                <Block title={t("pages.params")} level={2}>
                  <ParamTable entries={current().params ?? []} label={t("pages.params")} />
                </Block>
              </Show>
            </>
          )}
          </Show>
        </Show>
      </PageContent>
    </>
  );
}
