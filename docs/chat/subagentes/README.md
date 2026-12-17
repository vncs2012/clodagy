# Subagentes, limites e busca de skills no Clodagy 0.9.0

## Ensaio no chat nativo

Em 1 de dezembro de 2026, o perfil local `claude-empresa` executou a skill de projeto `analisar-pss` numa pasta temporária com duas cópias dos relatórios de memória do Clodagy. O pedido foi delegar a dois subagentes a leitura dos arquivos e identificar o maior PSS total em cada um.

A janela mostrou **Subagentes · 2 ativos** enquanto os dois leitores executavam. Ao final, o cabeçalho passou a **Subagentes · 2** e as duas entradas ficaram disponíveis no filtro **Resultados**. O perfil retornou **1.711,69 MiB** para “Dois chats Codex após a troca” e **103,91 MiB** para “Repouso após uso”. A leitura direta dos dois JSONs confirmou os valores. Eles são resultados da tarefa sobre relatórios anteriores.

![Perfil claude-empresa com dois subagentes em execução](claude-em-execucao.png)

O Claude identificou ambos pela função `Explore`. A lista usa a descrição da tarefa quando a função é o único nome informado. A função continua disponível ao expandir a linha. Na captura, uma segunda execução pediu a contagem dos cenários. O cabeçalho mostrou “Contar cenários chat” e “Contar cenários terminal” simultaneamente. As contagens de três e sete cenários conferiram com os arquivos. [Painel após a conclusão](resultados.png)

A janela do segundo ensaio usou uma cópia privada da build Linux. Depois de substituir essa cópia em disco com o aplicativo em execução, a consulta do Claude e a nova tarefa continuaram funcionando. O supervisor Linux abre a imagem do processo em execução por `/proc/self/exe`.

No Codex, o teste de teclado abriu a busca com `/`, filtrou `analisar-pss` e selecionou a skill com **Enter**. O campo de mensagem voltou a receber a digitação. A seleção e as consultas de uso mantiveram vazio o histórico da conversa de teste do Codex. O teste de teclado em egui também cobre **↓**, **Enter** e a recuperação de um caminho iniciado por barra ao pressionar **Esc**.

![Busca pela skill do projeto com o teclado](busca-de-skill.png)

O Codex CLI 0.172.0 retornou uma janela semanal. O Claude Code 2.1.333 retornou janelas de cinco horas e sete dias para o perfil de empresa. Esses intervalos podem variar com a conta. O Clodagy consulta novamente a pedido, usando o executável e o ambiente do perfil. A interface de consulta do Claude é experimental. Para o Antigravity via ACP, a tela informa que a consulta está indisponível.

## Verificação da build de produção

Os 35 testes Rust passaram, incluindo o teste com o executável local do ai-memory. O ensaio gráfico de regressão verificou duas conversas no mesmo projeto, 144 mensagens no histórico, preservação de rascunho e resposta parcial, falha de uma tarefa e interrupção isolada da outra.

Ubuntu Linux x86-64, janela em Xvfb e OpenGL por software com dois threads. Com uma CLI de teste aberta e o histórico em repouso após a navegação, o maior PSS foi **57,49 MiB** para o aplicativo e seu supervisor, **8,34 MiB** para a CLI e **65,83 MiB** no total simultâneo. Durante 2,06 s de amostragem o coletor não registrou ticks de CPU em nenhum dos grupos. Essa amostra descreve o cenário com a CLI de teste. [Medições completas](medicao-historico.json)

Para repetir o ensaio gráfico em um ambiente Linux com Xvfb e xdotool, execute na raiz do código-fonte.

```sh
cargo build --release --locked
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_chat.py --experience --measure /tmp/clodagy-historico.json
```
