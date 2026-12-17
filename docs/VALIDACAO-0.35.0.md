# Clodagy 0.35.0 · Fase 9

Esta versão melhora o uso em janelas pequenas, amplia os testes de tarefas simultâneas e inclui um instalador local para Ubuntu amd64. O Clodagy continua usando as CLIs instaladas no computador. Veja as [instruções de instalação](../README.md#instalação-no-linux-x86-64).

## Dois projetos em paralelo

O Codex CLI 0.177.1 recebeu uma tarefa da Oficina. Enquanto a resposta estava pendente, o Claude Code 2.1.339 recebeu uma tarefa da Loja. O Claude terminou primeiro. A verificação leu o histórico salvo no disco após cada resposta e confirmou que as mensagens permaneceram no projeto correto.

![Codex e Claude Code com tarefas em andamento nos respectivos projetos](chat/fase-9/clis-simultaneas.png)

O ensaio usou os executáveis instalados, com perfis temporários e respostas de modelo simuladas por um servidor local em `127.0.0.1`. O teste cobre a comunicação com as CLIs e o isolamento das conversas. Autenticação, cotas, latência e qualidade das respostas dos provedores externos ficam fora da medição. [Painel após a conclusão](chat/fase-9/clis-concluidas.png)

Em outros dois ensaios, duas equipes abriram quatro processos simultâneos com Codex e Antigravity simulados. Na Oficina, uma etapa falhou no primeiro ensaio e foi interrompida pela interface no segundo. Em ambos, só a etapa dependente ficou bloqueada. O outro ramo terminou e a [equipe da Loja concluiu as quatro etapas](chat/fase-9/concorrencia.png). Os testes conferiram processos, pastas, sessões, instruções e resultados persistidos.

## Interface

- O seletor de projeto quebra nomes longos em várias linhas ao abrir e abrevia a seleção ao fechar. A ordem e o filtro de estado continuam acessíveis. Veja o [Painel aberto](chat/fase-9/seletor-escuro.png), a [seleção aplicada](chat/fase-9/longo-escuro.png), os [Relatórios](chat/fase-9/lista-relatorio-claro.png) e as [Pendências](chat/fase-9/lista-pendentes-escuro.png).
- A barra superior destaca a seção ativa e o foco do teclado. Os contadores numéricos acima de 99 mostram `99+`. O texto ao passar o ponteiro informa o total.
- Em 500 × 430, a prévia de alterações do Git permite rolar o conteúdo mantendo a confirmação e os botões acessíveis. Os testes nos dois temas verificaram que a ação depende da confirmação, que a restauração pode ser desfeita e que a integração preserva a branch de origem. [Restaurar arquivos](chat/fase-9/revisar-checkpoint-diff-500.png) · [Integrar branch](chat/fase-9/integrar-diff-500-claro.png)

## Estabilidade durante a navegação

Após o aquecimento, a automação alternou entre Tarefas, Painel e Relatórios por cinco minutos. Usou 24 projetos, 720 tarefas, 17.280 mensagens e 8.640 registros de consumo sintéticos. Cada tela precisou reproduzir a imagem esperada na área de conteúdo. O teste registrou **462 trocas** e amostrou os recursos do processo do Clodagy a cada dois segundos.

| Período | CPU média¹ | Memória residente (MiB)² | Descritores | Threads |
| --- | ---: | ---: | ---: | ---: |
| Repouso inicial (10 s) | 0,00% | 151,14 | 17 | 14 |
| Navegação (300 s) | 26,82% | 151,14 | 17 | 14 |
| Repouso final (10 s) | 0,00% | 151,14 | 17 | 14 |

¹ 100% equivale a um núcleo. ² Mínimo e máximo das amostras de RSS, que inclui páginas compartilhadas. O [arquivo de medições](chat/fase-9/estabilidade.json) inclui também a memória proporcional (PSS), que varia com os outros processos ativos.

A mediana entre o início do comando e a detecção da tela foi **84,96 ms**. Em 95% das trocas, o tempo foi de até **123,02 ms**. A medição inclui o envio de eventos e a captura de tela. O ensaio usou X11 virtual, janela de 1130 × 740, renderização por software com quatro threads e intervalo programado de 650 ms entre comandos. O resultado representa esta carga e duração. Uma sessão de trabalho de várias horas com modelos ativos pode ter outro comportamento.

## Verificação da versão

- Ambiente de teste Ubuntu 26.04.1 LTS x86-64, Rust 1.93.1 e compilação release com dependências travadas. Os 220 testes Rust passaram, incluindo os que requerem PTY e tmux. Formatação, Clippy com avisos tratados como erro e Ruff nos scripts alterados passaram.
- Os [30 cenários gráficos](chat/fase-9/ensaios.json) passaram. A cobertura inclui retomada depois de uma falha, comparação, delegação, equipes, fila, terminais, preview e revisão de código. OpenCode foi exercitado com um simulador. A validação com uma conta autenticada continua pendente.
- O executável abriu e respondeu aos atalhos com glibc 2.35 e bibliotecas X11 extraídas do Ubuntu 22.04. Esse teste usou o kernel e o servidor X do ambiente de validação. A instalação em um sistema Ubuntu 22.04 completo ainda precisa ser verificada.
- Os dois pacotes contêm o mesmo binário. A instalação, a reinstalação e a remoção com dpkg em uma raiz temporária preservaram um perfil de teste. Também foram verificados o arquivo de menu, o ícone e o guia. O campo de mantenedor do pacote local usa o domínio reservado `.invalid` até a definição de um contato para publicação.

As [instruções para repetir os ensaios](../README.md#concorrência-e-estabilidade) usam o código-fonte. Todos os projetos dos testes são descartáveis.
