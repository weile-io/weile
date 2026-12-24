import { useEffect, type ComponentProps } from 'react';
import type { WeileApi } from '../api/types';
import { t } from '../i18n';
import { useQuitCover, useQuitQuestion, useQuitting } from '../lib/quit';
import { UnsavedQuestion } from './UnsavedQuestion';

/**
 * Die App unter den Dialogen. Sperrt sich auch beim Beenden; nur dieser Rahmen wird dafür neu gezeichnet, nicht die Ansicht
 * darin (bei 5.000 Notizen dauerte das länger als das Speichern).
 */
export function AppFrame({ inert, ...rest }: ComponentProps<'div'>) {
  const cover = useQuitCover();
  return <div {...rest} inert={inert || cover} />;
}

type Api = Pick<WeileApi, 'quitQuestionShown' | 'quitAnyway' | 'cancelQuit'>;

/** Liegt beim Beenden über allem, auch über Dialogen, und hält Klicks ab. Neben der App, nicht darin (`inert`). */
export function Quitting({ api }: { api: Api }) {
  const quitting = useQuitting();
  const question = useQuitQuestion();
  const ask = question?.ask;
  useEffect(() => {
    if (ask !== undefined) void api.quitQuestionShown(ask).catch((e) => console.error('Beenden:', e));
  }, [api, ask]);
  if (!quitting) return null;
  const answer = (p: Promise<void>) => void p.catch((e) => console.error('Beenden:', e));
  return question ? (
    <UnsavedQuestion windows={question.windows} onAnyway={() => answer(api.quitAnyway())} onCancel={() => answer(api.cancelQuit())} />
  ) : (
    <div className="wl-quitting" role="status">
      <p>{t('Weile wird beendet …')}</p>
    </div>
  );
}
