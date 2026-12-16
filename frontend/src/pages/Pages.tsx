import { Alert, Block, Card, Cluster, Code, EmptyState, Grid, NavButton, ObjectHeader, PageContent, Tag, Text, Trans } from "@kiesel-ui/kiesel";
import { useNavigate, useParams } from "@solidjs/router";
import { FileQuestion as FileQuestionIcon, House as HouseIcon, Pencil as PencilIcon } from "lucide";
import { For, Show, createEffect, createMemo } from "solid-js";
import { CopView } from "../components/CopView";
import { ParamValue } from "../components/ParamValue";
import { localized, useCatalog } from "../contexts/catalog";
import { useParamState } from "../contexts/params";
import { useSocket } from "../contexts/socket";
import { language, t } from "../i18n";
import { deviceName, normalizePath, pageIcon, pageName, parentPath, sectionRoot } from "../names";

/** A page of the catalog – the overview at /pages, the others below it: its sub pages, then its params */
export function Pages() {
  const { catalog } = useCatalog();
  const navigate = useNavigate();
  const params = useParams();
  const path = createMemo(() => normalizePath(params.pagePath));
  const page = createMemo(() => catalog().pages.find((p) => p.path === path()));
  const subPages = createMemo(() => catalog().pages.filter((p) => p.path !== "" && p.path !== path() && parentPath(p.path) === path()));
  const { socket, connected } = useSocket();
  // the gateway reads the page's params whose value isn't recent – on opening the page and after a reconnect
  createEffect(
    () => (connected() ? page()?.params : undefined),
    (pageParams) => {
      if (pageParams?.length) socket.emit("read", { params: pageParams });
    },
  );
  const follow = (e: MouseEvent, href: string) => {
    e.preventDefault();
    navigate(href);
  };

  return (
    <>
      <ObjectHeader
        icon={path() === "" ? HouseIcon : pageIcon(path())}
        type={path() === "" ? undefined : t("pages.type")}
        title={path() === "" ? t("pages.overview") : pageName(path())}
      />
      <PageContent>
        <Show
          when={page()}
          fallback={
            <EmptyState
              icon={FileQuestionIcon}
              title={t("pages.notFound.title")}
              description={<Trans id="pages.notFound.description" markup={{ path: () => <Code>{path()}</Code> }} />}
            />
          }
        >
          {(current) => (
            <>
              <Show when={sectionRoot(path()) !== path() && subPages().length > 0}>
                <Block title={t("pages.subPages")} level={2}>
                  <Grid min="240px" gap={2}>
                    <For each={subPages()}>
                      {(sub) => (
                        <NavButton
                          label={pageName(sub.path)}
                          icon={pageIcon(sub.path)}
                          count={sub.params?.length}
                          href={`/pages/${sub.path}`}
                          onClick={(e) => follow(e, `/pages/${sub.path}`)}
                        />
                      )}
                    </For>
                  </Grid>
                </Block>
              </Show>
              <Show when={current().view === "cop"}>
                <CopView device={current().params?.[0]?.device ?? "hg1"} />
              </Show>
              <Show when={!current().view && current().params?.length}>
                <Block title={t("pages.params")} level={2}>
                  <Grid min="300px" gap={4}>
                    <For each={current().params}>{(entry) => <ParamCard device={entry.device} name={entry.param} />}</For>
                  </Grid>
                </Block>
              </Show>
            </>
          )}
        </Show>
      </PageContent>
    </>
  );
}

/** One param of a page: its label and name, the device it belongs to, whether it can be written – and its value */
function ParamCard(props: { device: string; name: string }) {
  const { params } = useCatalog();
  const state = useParamState();
  const param = () => params().get(props.name);
  return (
    <Show when={param()} fallback={<Alert tone="danger" title={t("pages.missingParam", { name: props.name })} />}>
      {(p) => (
        <Card
          title={localized(p().label, language())}
          subtitle={<Code plain>{props.name}</Code>}
          footer={
            <Cluster gap={2}>
              <Tag mono>
                {deviceName(props.device)}
              </Tag>
              <Show when={!p().read}>
                <Tag tone="unknown">
                  {t("pages.notReadable")}
                </Tag>
              </Show>
              <Show when={p().write}>
                <Tag icon={PencilIcon}>
                  {t("pages.writable")}
                </Tag>
              </Show>
            </Cluster>
          }
        >
          <Text size="lg" weight="semibold" tabular>
            <ParamValue value={state.devices[props.device]?.[props.name]} param={p()} />
          </Text>
        </Card>
      )}
    </Show>
  );
}
