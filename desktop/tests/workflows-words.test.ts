import { describe, expect, it } from 'vitest';
import { en } from '../src/messages/en';
import { zhCN } from '../src/messages/zh-CN';
import { ja } from '../src/messages/ja';
import {
  workflowsLabelsEn, workflowsLabelsZh, workflowsLabelsJa,
  workflowsHintsEn, workflowsHintsZh, workflowsHintsJa,
} from '../src/messages/workflows';

describe('workflow words', () => {
  it('has the same labels and sentences in all three catalogues', () => {
    for (const labels of [workflowsLabelsZh, workflowsLabelsJa]) expect(Object.keys(labels)).toEqual(Object.keys(workflowsLabelsEn));
    for (const hints of [workflowsHintsZh, workflowsHintsJa]) expect(Object.keys(hints)).toEqual(Object.keys(workflowsHintsEn));
    // 11 labels and 3 sentences of these are the saved workflows', 4 labels the composer's and the tray's (the menu bar's on a
    // Mac), 9 labels and 4 sentences the controls of a run while it runs, 7 labels and 9 sentences the settings of workflows.
    expect(Object.keys(workflowsLabelsEn)).toHaveLength(106);
    expect(Object.keys(workflowsHintsEn)).toHaveLength(36);
  });
  it('places labels and sentences where the shared wording checks see them', () => {
    for (const [catalogue, labels, hints] of [
      [en, workflowsLabelsEn, workflowsHintsEn], [zhCN, workflowsLabelsZh, workflowsHintsZh],
      [ja, workflowsLabelsJa, workflowsHintsJa],
    ] as const) {
      expect(catalogue.label.workflows).toBe(labels);
      expect(catalogue.hint.workflows).toBe(hints);
      expect(catalogue.label.trace.view.workflows).toBe(labels.Workflows);
      for (const value of Object.values(labels)) expect(value).not.toMatch(/[.。]$/);
      for (const value of Object.values(hints)) expect(value).toMatch(/[.。]$/);
      expect(catalogue.model.usageLimit.what).toMatch(/[.。]$/);
    }
  });
});
