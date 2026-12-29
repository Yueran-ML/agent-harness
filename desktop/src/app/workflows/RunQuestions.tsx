import { useState } from 'react';
import { ApprovalCard } from '../ApprovalCard';
import { useWords } from '../locale';
import type { PendingRunQuestion, RunQuestionsProps } from './runs';

function Question({ question, onAnswer, onSkip }: {
  question: PendingRunQuestion;
  onAnswer: RunQuestionsProps['onAnswer']; onSkip: RunQuestionsProps['onSkip'];
}) {
  const words = useWords();
  const [skipping, setSkipping] = useState(false);
  const agent = question.agent;
  return <div className="workflow-question" data-test="workflow-question" data-request-id={question.requestId}>
    {skipping ? <p role="status">{words.label.workflows.Skipped}</p> : <>
      <ApprovalCard approval={question} cancelling={false} keys={false}
        about={[question.run_name ?? question.run_id, agent?.label].filter(Boolean).join(' · ')}
        onAnswer={outcome => onAnswer(question.requestId, outcome, false)}
        onForRun={question.run_standing ? () => onAnswer(question.requestId, 'allowed-once', true) : undefined} />
      {agent && <button type="button" className="btn btn-quiet" onClick={() => {
        if (!window.confirm(`${agent.label}\n${words.label.workflows['Skip permanently?']}`)) return;
        setSkipping(true);
        void Promise.resolve(onSkip(question.run_id, agent.key)).finally(() => setSkipping(false));
      }}>{words.label.workflows.Skip}</button>}
    </>}
  </div>;
}

export function RunQuestions({ questions, onAnswer, onSkip }: RunQuestionsProps) {
  return <div className="workflow-questions" data-test="workflow-questions">
    {questions.map(question => <Question key={`${question.run_id}:${typeof question.requestId}:${question.requestId}`}
      question={question} onAnswer={onAnswer} onSkip={onSkip} />)}
  </div>;
}
