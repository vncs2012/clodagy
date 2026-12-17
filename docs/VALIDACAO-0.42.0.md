# Clodagy 0.42.0 · Paralelismo de equipes e Mosaico

A fase 5 acrescenta [três modos de execução](../README.md#paralelismo-da-equipe) às equipes e o [Mosaico de tarefas](../README.md#mosaico-de-tarefas) ao Painel. As capturas usam perfis temporários, dados fictícios e CLIs de teste.

## Equipes

![Duas execuções simultâneas com um arquivo em comum e a integração manual sinalizada](chat/paralelismo/fluxo.png)

| Ensaio | Resultado |
|---|---|
| [Duas etapas com worktrees próprias](chat/paralelismo/pastas.png) | Duas CLIs chegaram à barreira de espera antes de qualquer uma ser liberada. As duas editaram `cadastro.txt` em branches distintas. O arquivo alterado e o arquivo novo da pasta principal ficaram intactos. |
| QA e testes da primeira alteração | As duas etapas usaram a pasta de Cadastro A e leram o conteúdo de A. O Fluxo sinalizou o caminho editado também por B. A etapa que dependia das duas branches ficou bloqueada, sem criar uma sessão. |
| [Alteração após o preparo](chat/paralelismo/alterado.png) | Uma modificação externa em A bloqueou seu envio, QA e Testes. B pôde concluir. |
| [Receita após o parecer de QA](chat/paralelismo/receita.png) | O comando exigia o texto que só existia em A. A prévia indicou a pasta de A, a validação saiu com código zero nessa pasta e o registro coincidiu com a versão do parecer. |
| [Em sequência, sem Git](chat/paralelismo/sequencia.png) | A segunda etapa independente aguardou a liberação e a conclusão da primeira. Ambas usaram a pasta principal. |

O aviso compara caminhos modificados na última consulta. Não há monitoramento contínuo. As verificações de versão ocorrem nos limites das etapas e validações. Alterações desfeitas entre verificações podem passar despercebidas. Worktrees não isolam o acesso das CLIs a arquivos externos, redes ou bancos de dados.

## Mosaico

![Quatro tarefas fixadas entre projetos](chat/paralelismo/mosaico.png)

A busca, o filtro por projeto, a troca de posição, a remoção, a restauração após reinício e a abertura de uma tarefa de outro projeto passaram. Em [700 pixels de largura](chat/paralelismo/estreito.png), os cartões ficaram em uma coluna com rolagem.

Os atalhos abriram o plano, a liberação de QA e o [parecer pendente](chat/paralelismo/parecer.png) sem avançar a rodada. Abrir o [pedido completo da CLI](chat/paralelismo/pedido.png) não enviou resposta. A CLI só recebeu a recusa após o clique explícito.

### Medições locais

O ensaio usou Xvfb, renderização por software, três projetos e seis tarefas sintéticas, sem iniciar turnos de agente. Das 14 trocas entre dois e quatro cartões, o tempo mediano do clique até o primeiro quadro reconhecido foi de **25,89 ms**. O percentil 95 foi de **38,56 ms**. Veja as [amostras e o hash do executável](chat/paralelismo/medicoes.json).

| Cartões | Pico de memória PSS do aplicativo | Janela em repouso | Incremento de CPU observado |
|---|---:|---:|---:|
| 2 | 51,86 MiB | 4,071 s | 0 ticks |
| 4 | 66,22 MiB | 4,068 s | 0 ticks |

Os picos representam o processo inteiro e variam entre execuções. A amostra curta não mede carga sustentada, consumo das CLIs ou o desempenho com quatro agentes produzindo saída intensa. Nenhuma economia de tokens foi estimada.

## Reprodução

Os testes gráficos requerem Linux, Python 3.11 ou posterior com Pillow, Git, Xvfb e xdotool. Usam uma pasta temporária para cada perfil.

```sh
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked -- --include-ignored
cargo build --release --locked
python3 scripts/validate_parallelism.py --out /tmp/clodagy-pastas
python3 scripts/validate_mosaic.py --out /tmp/clodagy-mosaico
python3 scripts/validate_mosaic_decisions.py --out /tmp/clodagy-decisoes
```

## Verificações da versão

- Passaram 327 testes em Rust, a formatação, o Clippy e o Ruff nos três scripts novos.
- Foram exercitados 51 cenários gráficos durante a fase, incluindo sete novos. Após corrigir a pasta na prévia das receitas, foram repetidos os sete novos cenários e os 12 de conversa, pareceres, receitas e conhecimento.
- A regressão incluiu a fila, conversa lateral, retomada, correção, memória local, importação de equipes e execução assistida com provedor de teste local. Os 42 arquivos verificados dos scripts da seu-bugnaldo mantiveram seus hashes SHA-256.
- Binário Linux x86-64 com versão máxima de símbolo GLIBC_2.35. SHA-256 `416de050f55b98a2aa484722377430917a9c73a4d0dd620270524d5191e85323`.
