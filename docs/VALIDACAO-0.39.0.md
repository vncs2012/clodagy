# Clodagy 0.39.0 · Correções supervisionadas

Na fase 2, o Clodagy prepara uma correção a partir das instruções aprovadas da equipe. Abra **Equipes → Fluxo** ou **Atividade**, selecione a etapa reprovada e escolha **Pedir correção**. O [guia de uso](../README.md#corrigir-uma-etapa-reprovada) explica a escolha do responsável, o limite de duas correções e a revisão do contexto.

![Prévia da correção com implementação, QA e entrega, sem repetir a triagem](chat/equipes-correcao/revisao.png)

## Resultado dos cenários

| Cenário | Resultado observado |
|---|---|
| Prévia e descarte | Abrir, editar e descartar o motivo preservou a rodada original. Nenhum pedido saiu antes da confirmação. |
| [Correção aprovada](chat/equipes-correcao/concluida.png) | O responsável recebeu a falha. A nova análise de QA usou outra conversa, sem o relato do responsável. Só a aprovação da nova versão liberou a entrega. |
| [Reprovação repetida](chat/equipes-correcao/repeticao.png) | O mesmo papel repetiu a mesma evidência. A entrega ficou bloqueada e o ciclo terminou com dois pedidos na tentativa de correção. |
| Reinício do Clodagy | Os resultados anteriores, os novos recibos e os vínculos com as tarefas foram preservados. Nenhum pedido foi repetido. |
| [Fluxo tradicional](chat/equipes-correcao/liberacao.png) | O QA aguardou liberação manual. A receita local conferiu o arquivo na mesma versão Git antes da entrega. |

As conversas de correção preservam as instruções, as restrições e os critérios da rodada. Os testes conferiram os textos enviados, inclusive a ausência de marcadores privados da triagem, dos relatos antigos e do rascunho descartado. Uma referência que continuar necessária deve ser selecionada novamente. Os ciclos anteriores à versão 0.39.0 não guardavam o plano original e precisam de uma nova execução para habilitar a correção.

## Volume de texto

Nos dois ensaios, um cadastro fictício foi reprovado pelo campo de e-mail vazio. Comparamos o que foi enviado **depois da reprovação** ao reiniciar a equipe com `@todos` ou pedir uma correção. A primeira rodada é comum aos dois caminhos e ficou fora da conta. Os valores são a soma dos bytes em UTF-8 dos pedidos capturados pela CLI de teste.

| Instrução de triagem | Repetir a equipe · 4 pedidos | Pedir correção · 3 pedidos | Redução de texto |
|---|---:|---:|---:|
| Curta | 1.445 bytes | 1.422 bytes | 1,6% |
| Longa, com uma frase repetida 100 vezes | 8.627 bytes | 1.422 bytes | 83,5% |

**Os percentuais medem texto enviado.** O exemplo longo foi construído para mostrar o efeito de eliminar uma etapa com instruções extensas. Não há estimativa de redução de custo ou de tokens reais. O motivo da correção também ocupa espaço e pode superar o volume economizado em uma equipe pequena. Respostas, ferramentas, contexto carregado pela CLI e cache afetam o consumo.

A prévia exibe caracteres preparados antes de eventuais notas de liberação. O total da rodada usa os dados de entrada, cache e saída informados pelas CLIs para o primeiro turno de cada agente. O painel indica quando a cobertura é parcial. Planejamento, síntese e mensagens posteriores ficam fora dessa soma. O teste usou contadores simulados para verificar o registro e a restauração desses dados.

## Integrações locais

A correção usa as CLIs já configuradas. O planejamento da correção ocorre no Clodagy, sem uma consulta ao orquestrador. Os testes usaram perfis descartáveis, Git e arquivos fictícios. Não enviamos tarefas ao GitLab nem a provedores externos.

A verificação da instalação local da seu-bugnaldo comparou os hashes de 42 arquivos de scripts, incluindo `contexto_qa.py`. A função `compactar_conhecimento` reduziu uma amostra com regras repetidas de 509 para 249 caracteres e preservou a regra distinta. Esse ensaio é separado da comparação acima. Importar uma equipe não executa automaticamente os scripts da skill.

## Reprodução

Com Rust, Git, Python 3, Pillow, Xvfb e xdotool instalados, execute na raiz do projeto. Os testes de integração também usam tmux e recursos locais de terminal.

```sh
cargo fmt --all --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_team_correction.py --binary target/release/clodagy
python3 scripts/validate_team_correction.py --binary target/release/clodagy --short
python3 scripts/validate_team_repair_flow.py --binary target/release/clodagy
```

## Verificações da versão

- Passaram 285 testes em Rust, com integração local de ai-memory, tmux e fila de validação. O teste do tmux passou a esperar a gravação dos dados pela shell e passou em mais cinco execuções consecutivas. A alteração ficou no teste. A formatação, o Clippy e o Ruff passaram.
- Passaram 33 cenários gráficos em X11 virtual. Foram seis de correção e comparação de texto, doze de aceite, conhecimento e chat, três de importação e doze de regressão. O teste gráfico de importação assistida clicou na tela anterior em uma execução paralela. A repetição isolada com Claude Code instalado e provedor simulado local passou.
- O executável Linux x86-64 foi verificado com as bibliotecas do Ubuntu 22.04 e requer símbolos da glibc até GLIBC_2.35. SHA-256 `a6542b2b5167b6ce5e6f93a4696f0d982bf558f249b86b5dfb0af0ab00990be8`.
