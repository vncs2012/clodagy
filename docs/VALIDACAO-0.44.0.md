# Clodagy 0.44.0 · Sugestões de memória e economia das equipes

Os testes usaram perfis e projetos temporários, dados de exemplo, CLIs simuladas e uma tela virtual X11. As simulações verificaram os pedidos enviados e os dados salvos. Os valores de tokens das imagens são exemplos. Nenhuma conta real foi usada para gastar tokens ou medir economia financeira.

## Sugestões de memória

![Aprendizado sugerido para a etapa de QA e prévia da nota](chat/inteligencia/previa.png)

O [guia de sugestões](../README.md#sugestões-de-memória) descreve a revisão antes do envio. Os ensaios incluíram as seguintes verificações.

| Ensaio | Resultado observado |
|---|---|
| Restrição por projeto, equipe e papel | A [lista de sugestões do QA](chat/inteligencia/sugestoes.png) foi idêntica com e sem três notas reservadas a outros destinos. Os textos dessas notas ficaram fora de todos os pedidos. |
| Rascunho sem anexo | Abrir a prévia e preparar o texto não iniciou turnos. Depois da confirmação da rodada, nenhum dos três pedidos continha o rascunho. |
| [Trecho anexado](chat/inteligencia/anexo.png) | Só o pedido do QA recebeu o trecho. O teste também verificou o parecer, os papéis e o consumo registrado nos recibos. |
| [Histórico do mesmo papel](chat/inteligencia/historico.png) | A busca usou o título e o objetivo, sem classificar pelo texto interno da conversa. A prévia e a edição do trecho foram exercitadas com o `ai-memory` local e com o histórico do Clodagy. |
| Correspondência local | Os testes em Rust verificaram acentos, prioridade dos termos, palavras genéricas, remoção de notas e mudança de objetivo. A consulta ao GALES usa os nomes dos documentos e as notas disponíveis no catálogo solicitado. |

## Economia das equipes

![Consumo de Implementação, QA e Triagem na mesma equipe](chat/inteligencia/papeis.png)

No [relatório de economia](../README.md#economia-das-equipes), a primeira rodada executou triagem, implementação e QA. Após a reprovação, a correção repetiu implementação e QA. Cada uma das cinco etapas informou 250 tokens de entrada, dos quais 100 vieram da leitura de cache, e 15 de saída.

| Medida | Valor conferido na interface e no CSV |
|---|---|
| Tokens medidos | 1.325 no total. Foram 750 de entrada sem cache, 500 de leitura de cache e 75 de saída. |
| Etapa não repetida | Uma triagem, com 265 tokens de referência histórica. |
| Consumo por papel | 530 na implementação, 530 no QA e 265 na triagem. |
| [Por equipe](chat/inteligencia/equipes.png) e [por agente](chat/inteligencia/agentes.png) | O ensaio acrescentou um fluxo antigo com outro perfil, com uma etapa sem medição e sem registro de reaproveitamento. O registro antigo não produziu uma estimativa. |
| [Últimos sete dias](chat/inteligencia/economia.png) | O filtro excluiu o fluxo de 40 dias atrás. A exportação respeitou o filtro e manteve os conteúdos das tarefas, das evidências e os caminhos de teste fora do CSV. |

Os 265 tokens estimados são o uso anterior da triagem. O consumo de repetir essa etapa permanece desconhecido. A estimativa não reduz o total medido e não altera o orçamento. O ensaio também registrou a [janela de 500 pixels](chat/inteligencia/compacto.png). As retomadas após cota baixa e esgotada verificaram, respectivamente, a referência de 130 tokens de uma etapa concluída e a ausência de referência para uma etapa interrompida.

## Reprodução

Os scripts gráficos abaixo usam Python 3.11 ou posterior com Pillow, Git, Xvfb e xdotool. O teste de CSV exige xclip. O teste de memória sem `--local` exige o executável ai-memory. Os testes Rust com terminal precisam de PTY e tmux.

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_team_suggestions.py --out /tmp/clodagy-sugestoes
python3 scripts/validate_team_memory.py --suggestion --out /tmp/clodagy-memoria
python3 scripts/validate_team_memory.py --suggestion --local --out /tmp/clodagy-local
python3 scripts/validate_team_economy.py --out /tmp/clodagy-economia
python3 scripts/validate_team_quota.py --out /tmp/clodagy-cota
```

## Verificações da versão

- Passaram os 354 testes em Rust, o Clippy, a formatação e o Ruff nos scripts novos ou alterados.
- O teste gráfico de integração local no tema claro excedeu o tempo de espera em uma execução paralela. A repetição isolada passou, inclusive a verificação do commit de destino. O teste no tema escuro passou na primeira execução.
- Os 42 arquivos de scripts verificados da seu-bugnaldo preservaram os hashes SHA-256.
- SHA-256 do executável Linux x86-64 testado em Xvfb `5c30465a7de19eb19086de055cb94d5affd9378b9cd5ff51ba880da2c39d7b05`. A maior versão de símbolo da glibc exigida é GLIBC_2.35.
