/**
 * The words of the people of a project (PROTOCOL.md, "People"; "Smart bins, sound classes and beats"), in English, Chinese and
 * Japanese, each said by its English as the jobs of photos are (`messages/photoJobs.ts`): the People window, the Collections and their
 * smart bins, and the People and Sound columns of the media pool.
 *
 * The catalogues hold its labels (which end without a full stop) under `label.studio.people`, and its sentences (which end with one)
 * under `hint.studio.people`.
 */
const entries = {
  'People Management': ['人物管理', '人物の管理'],
  'No people were found in this media.': ['这个媒体里没有找到人物。', 'このメディアに人物は見つかりませんでした。'],
} as const;

export type PeopleText = keyof typeof entries;
/** The words that are sentences: those whose English ends with a full stop. The others are labels. */
export type PeopleSentence = Extract<PeopleText, `${string}.`>;
export type PeopleLabel = Exclude<PeopleText, PeopleSentence>;

type Language = 'en' | 'zh' | 'ja';
const said = (key: string, value: readonly [string, string], language: Language): string => (language === 'en' ? key : value[language === 'zh' ? 0 : 1]);
const isSentence = (key: string): boolean => key.endsWith('.');
const labels = (language: Language): Record<PeopleLabel, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => !isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PeopleLabel, string>;
const sentences = (language: Language): Record<PeopleSentence, string> =>
  Object.fromEntries(Object.entries(entries).filter(([key]) => isSentence(key)).map(([key, value]) => [key, said(key, value, language)])) as Record<PeopleSentence, string>;

/** Its labels, as `label.studio.people` of the catalogues has them. */
export const peopleLabelsEn = labels('en');
export const peopleLabelsZh = labels('zh');
export const peopleLabelsJa = labels('ja');
/** Its sentences, as `hint.studio.people` of the catalogues has them. */
export const peopleHintsEn = sentences('en');
export const peopleHintsZh = sentences('zh');
export const peopleHintsJa = sentences('ja');
