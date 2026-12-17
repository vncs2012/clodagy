# Memória, skills e atividade no Clodagy 0.6.0

## Usar no chat

Ao criar uma conversa, o Clodagy ativa a memória daquela tarefa se encontrar o executável local do ai-memory. Nas tarefas de versões anteriores, abra **Memória → Ativar nesta tarefa** para incluir o histórico disponível. **Memória ativa → Pausar memória** suspende leituras e gravações. O diretório já gravado continua no disco. Reativar a memória reutiliza o mesmo diretório.

Escolha o agente no compositor ou pressione **Ctrl+Alt+G**. Na abertura de uma conexão, o Clodagy busca a última gravação e indica no chat a origem do contexto. Uma falha de leitura, uma revisão antiga ou um utilitário indisponível produzem um diagnóstico. Nesse caso a CLI recebe o histórico recente disponível no próprio Clodagy. Ao reabrir a janela, os históricos e os painéis reaparecem. O próximo envio inicia a CLI.

O botão **Skills** permite buscar as skills anunciadas pelo perfil conectado depois do primeiro envio. Escolher uma delas prepara um rascunho. Acrescente a instrução e envie. O Claude Code recebe sua invocação com barra. O Codex recebe a referência ao arquivo devolvido por `skills/list` como um item nativo de `turn/start`. Os catálogos e as permissões pertencem à CLI selecionada. Essa integração foi exercitada com Claude Code e Codex. [Skills do Claude Code](https://code.claude.com/docs/en/skills) · [App Server do Codex](https://developers.openai.com/codex/app-server/)

Durante a conexão, o cabeçalho mostra o PID da CLI. A área de atividade exibe os eventos do turno, incluindo comandos, mudanças de arquivos ou ferramentas quando o agente os comunica. Os pedidos compatíveis de autorização aparecem no chat. Os detalhes de atividade são transitórios e limitados aos 12 últimos eventos. A lista de processos do sistema e as atividades internas que o provedor não expõe ficam fora desse painel.

## Armazenamento e limites

O Clodagy cria uma chave aleatória de 128 bits por tarefa e armazena seus dados em `<configuração do Clodagy>/ai-memory/<chave>/`, fora da pasta do projeto. A chave acompanha a tarefa ao renomear, mover abas e reabrir a janela. Um worker com fila limitada atende as operações em ordem. A cada gravação ou leitura, ele inicia o executável com transporte MCP por stdio, diretório privado e embeddings desativados. O processo termina após a operação.

As ferramentas oficiais `memory_write_page` e `memory_read_page` acessam uma página de caminho exato. A leitura verifica a chave e o número de mensagens da revisão. A gravação contém trechos das quatro primeiras mensagens, de até 768 caracteres cada, e até 24 mensagens recentes dentro de 24 KiB. O histórico visível segue o limite próprio do aplicativo. Decisões no meio de uma conversa longa podem ficar fora do contexto compartilhado. Os registros incluem texto de usuário e respostas visíveis. Cada CLI escolhida recebe o contexto nas condições normais da sua conta. Os agentes que trabalham na mesma pasta continuam podendo ver seus arquivos conforme suas permissões.

O diretório de configuração é `$XDG_CONFIG_HOME/clodagy` ou `~/.config/clodagy`. `CLODAGY_CONFIG_DIR` permite usar uma configuração separada. Encerrar uma aba preserva os dados da memória no disco. A versão atual não inclui um comando gráfico de exclusão dessas cópias.

## Executável local

Os pacotes Linux incluem o ai-memory **3.7.5** para Linux x86_64. A ordem de busca começa com `CLODAGY_AI_MEMORY` quando definido, depois `~/.local/bin/ai-memory`, os diretórios absolutos do PATH e, por fim, o executável que acompanha o Clodagy. Para usar uma instalação em outro caminho, execute o aplicativo assim:

```sh
CLODAGY_AI_MEMORY=/caminho/absoluto/ai-memory ./target/release/clodagy
```

A memória das tarefas usa apenas o executável, em um processo local iniciado quando necessário. Os ensaios históricos abaixo usaram o ai-memory 3.6.6. [Distribuição e checksums da versão empacotada](https://github.com/akitaonrails/ai-memory/releases/tag/v3.7.5)

## Teste com duas tarefas na mesma pasta

Em 1 de dezembro de 2026, a janela nativa executou o perfil local `claude-empresa` (Claude Code 2.1.333) e o Codex CLI 0.172.0. Duas abas usaram a mesma pasta temporária vazia. O Claude inventou os identificadores. As perguntas originais e o pedido de troca não continham nenhum deles. O teste conferiu cada página gravada, pediu ao agente de destino todos os codinomes visíveis na sua tarefa e verificou a origem da leitura no aplicativo.

| Tarefa | Resposta do Claude | Identificador devolvido pelo Codex |
| --- | --- | --- |
| Nome do barco | Velmarzo-48271 | Velmarzo-48271 |
| Nome do satélite | Velunthra-48271 | Velunthra-48271 |

Os dois testes passaram, inclusive a asserção de ausência do identificador vizinho. A pasta terminou vazia. O resultado foi reaberto em dois painéis, com zero processos de agente restaurados. Um teste separado com 31 mensagens por tarefa recuperou a decisão inicial depois de ela sair da janela recente e rejeitou uma revisão incompatível. [Respostas reais](resultado.json) · [Captura dos dois painéis](duas-tarefas.png)

Em um segundo projeto temporário, duas skills de teste com o mesmo nome continham recibos diferentes em `.claude/skills/recibo-local/SKILL.md` e `.agents/skills/recibo-local/SKILL.md`. Após selecionar **recibo-local** pelo menu e enviar, o Claude devolveu `RECIBO-4bc87d707198` e o Codex devolveu `RECIBO-344f4547a91d`. [Seleção no Claude](skill-claude.png) · [Execução no Codex](skill-codex.png)

## Recursos da build de produção

Ubuntu 26.04.1 LTS, Linux x86_64, Xvfb, janela 1130 × 740 e Mesa por software. O medidor lê PSS de `smaps_rollup` e ticks de CPU do processo e de seus descendentes a cada 200 ms. O grupo do aplicativo inclui seus supervisores. As colunas abaixo mostram o maior PSS observado em janelas de aproximadamente dois segundos após cada etapa.

| Estado | Clodagy, MiB | CLIs e descendentes, MiB | Total observado, MiB |
| --- | ---: | ---: | ---: |
| Janela antes do envio | 57,00 | 0 | 57,00 |
| Dois perfis claude-empresa após as respostas | 50,86 | 1.041,49 | 1.092,34 |
| Dois Codex após a troca | 52,16 | 1.659,54 | 1.711,69 |

O processo do ai-memory já havia saído nessas amostras. Em uma medição auxiliar do utilitário com uma base nova, iniciar o serviço stdio, gravar uma página curta e lê-la levou 220 ms. O PSS do utilitário logo após a leitura foi 41,70 MiB. As duas bases do ensaio ocuparam cerca de 1,2 MiB em disco cada. Tamanho, tempo e consumo variam com a carga e o ambiente.

O ensaio de terminais na mesma build exercitou uma e quatro sessões, aproximadamente 14,9 MB de saída, oito ciclos de abertura e encerramento e restauração do layout. Na rajada, o aplicativo atingiu 73,91 MiB de PSS e usou 119,38% de um núcleo. No repouso após uso, atingiu 74,03 MiB e acumulou zero ticks de CPU nos 4,17 segundos observados. [Amostras de chat](medicoes-chat.json) · [Medições dos terminais](medicoes-terminal.json)

## Reproduzir

Na raiz do projeto, compile com o toolchain fixado e execute os testes. O teste ignorado usa o binário real do ai-memory. O último comando requer Xvfb, xdotool, Pillow e os dois perfis locais autenticados. A opção `--live` envia perguntas reais por essas contas. O script imprime o diretório temporário das evidências.

```sh
cargo build --release --locked
cargo test --release --locked
cargo test --release --locked real_ai_memory -- --ignored
xvfb-run -a -s '-screen 0 1500x950x24' python3 scripts/validate_task_memory.py --live
```
