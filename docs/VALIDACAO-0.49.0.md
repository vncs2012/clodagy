# Clodagy 0.49.0 · Apoio entre agentes

Em 14 de dezembro de 2026, a versão Linux x86-64 foi verificada com perfis e pastas temporários. O cenário principal usou três conversas distintas, uma vaga de execução e uma única autorização na prévia. O aplicativo enviou cinco turnos na ordem **Triagem → Verificação → Pesquisa → Verificação → Triagem**. Só a resposta final encerrou a etapa.

| Seleção dos papéis | Consulta em andamento |
|---|---|
| ![Verificação e Pesquisa autorizadas](chat/delegacao/previa.png) | ![Pesquisa atende a solicitação de Verificação](chat/delegacao/consulta.png) |

| Retorno à Triagem | Tentativa de ciclo |
|---|---|
| ![Resultado concluído no tema claro](chat/delegacao/retorno.png) | ![Rodada interrompida antes de repetir um papel](chat/delegacao/ciclo.png) |

## Resultados

| Verificação | Resultado observado |
|---|---|
| Rust | 448 testes passaram, incluindo os normalmente ignorados. A base 0.48.0 passou nos 434 testes que já tinha. |
| Análise estática | Formatação, Clippy em desenvolvimento e produção com avisos tratados como erros e Ruff nos dois scripts passaram. |
| Apoio no desktop | Sete cenários passaram em Xvfb. A cadeia completa funcionou nos temas claro e escuro, com e sem projeto. O aplicativo manteve as três conversas após reabrir. O consumo acumulado foi de 500 tokens simulados, 100 por turno. |
| Interrupções | O ciclo parou no terceiro turno. Um papel sem autorização foi recusado após o primeiro. O teto de 200 tokens impediu o terceiro turno. Ao reabrir durante uma consulta, o aplicativo manteve a etapa interrompida e não reenviou mensagens. Com apoio desativado, o pedido em JSON ficou como texto na conversa original. |
| Regressão no desktop | Doze cenários passaram. Foram duas rodadas de chat, duas de paralelismo, cinco de parecer e três de validação local por receita. Incluem alteração do candidato e recusa do parecer. |
| API móvel | Durante a consulta, o painel identificou Pesquisa e exibiu um agente ativo. As duas conversas em espera recusaram envios com HTTP 409. Depois do retorno e da reabertura, as duas voltaram a aceitar entradas e a tarefa principal voltou a apontar para Triagem. |
| Painel móvel | O teste no Chromium passou com o servidor local, incluindo pareamento, tarefas, sala, fluxo, pendências, alertas e economia. As ações de planejamento pelo navegador não iniciaram etapas. |

## Limites desta validação

O teste usou o aplicativo compilado e uma CLI Codex simulada. Ele verifica as mensagens, autorizações, sessões e limites que o Clodagy controla. A decisão de um modelo real de consultar um colega, a qualidade das respostas e a cobrança real do provedor ficaram fora do ensaio. O limite de tokens depende dos dados fornecidos pela CLI e é verificado entre turnos. Um turno já iniciado pode ultrapassar o teto.

A seleção de apoio é local e vale para uma nova rodada confirmada no chat de equipe. A retomada, a correção, o agendamento e os subagentes nativos de uma skill não recebem essa autorização. Os testes móveis usaram apenas a máquina local, com Tailscale substituído por um programa inerte.

## Reprodução

Use o [guia de compilação e distribuição](../README.md#desenvolvimento-e-distribuição) para preparar o executável. Os testes gráficos precisam de Xvfb, xdotool e Pillow. O painel móvel também usa Node.js, Playwright e Chromium. Os testes de integração usam sockets locais e tmux.

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --release --all-targets -- -D warnings
cargo test --locked -- --include-ignored --test-threads=3
ruff check scripts/validate_mobile.py scripts/validate_team_chat.py

for caso in chain cycle disabled unauthorized budget restart
do
    python3 -B scripts/validate_team_chat.py --delegation "$caso"
done
python3 -B scripts/validate_team_chat.py --delegation chain --light --project
python3 -B scripts/validate_team_chat.py
python3 -B scripts/validate_team_chat.py --project
python3 -B scripts/validate_team_chat.py --parallel
python3 -B scripts/validate_team_chat.py --parallel --light
for caso in pass fail manual changed pending
do
    python3 -B scripts/validate_team_chat.py --verdict "$caso"
done
for caso in ok changed fail
do
    python3 -B scripts/validate_team_chat.py --recipe "$caso"
done
python3 -B scripts/validate_mobile.py --delegation
python3 -B scripts/validate_mobile.py
python3 -B scripts/validate_distribution.py dist/clodagy_0.49.0_amd64.deb dist/clodagy-0.49.0-linux-x86_64.tar.gz
```
