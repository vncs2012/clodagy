# Uma tarefa com mais de um agente

O Clodagy 0.3 abre a troca pelo botão **Trocar agente…** de cada terminal. **Ctrl+Alt+G** abre o seletor para a aba em foco. Ele funciona inclusive com o processo anterior encerrado. A troca é manual e cada CLI apresenta suas próprias mensagens de limite, login e permissão.

A aba e a pasta identificam a tarefa. Cada execução tem ID, processo, PTY e histórico em memória próprios. Ao confirmar a troca, o Clodagy reutiliza um terminal ativo daquele perfil na tarefa ou inicia a CLI local escolhida. Uma falha de abertura mantém a origem selecionada. Se uma CLI encerrar depois de iniciar, seu código de saída fica visível. **Terminais da tarefa** permite voltar à origem. Processos anteriores podem continuar trabalhando na mesma pasta. O cabeçalho mostra a contagem, e **Ações → Interromper** ou **Encerrar só este processo** atua no terminal escolhido.

O resumo é opcional. O botão de inclusão copia uma seleção ou um trecho recente da grade do terminal, limitado a 60 linhas e ao espaço disponível no editor de 12.000 caracteres. A pessoa pode editar o trecho, descartá-lo ou complementar o objetivo e os próximos passos. O destino recebe o texto apenas ao escolher **Revisar resumo → Colar no terminal**. As quebras de linha viram espaços, caracteres de controle são removidos e a CLI recebe a colagem delimitada quando habilitada. A tecla Enter fica sob controle do usuário.

A sessão nativa do provedor, a autenticação e a memória interna de cada CLI pertencem à própria ferramenta. O Clodagy compartilha a pasta e o trecho escolhido. Um limite do Claude continua sendo aplicado pelo Claude.

O arquivo local de organização salva os perfis, os IDs das execuções e o terminal selecionado da tarefa. Abas anteriores são lidas como tarefas com um único terminal. O formato passa da versão 1 para a 2 ao salvar. Rascunhos, credenciais e transcrições ficam fora desse arquivo. Reabrir a janela restaura a organização e deixa os processos parados até uma ação do usuário.

## Validação

- Linux x86-64, X11 e build release. Claude Code e Codex CLI instalados no ambiente de teste foram abertos na mesma aba, com os fluxos oficiais de boas-vindas e login. O retorno ao Claude recuperou o processo inicial. O teste terminou antes do login e do envio de mensagens aos provedores.
- Duas execuções locais do programa de teste em PTYs independentes registraram o mesmo diretório de projeto. A troca preservou uma única aba. A captura de saída ficou disponível para edição. O registro de entrada do destino ficou vazio até a ação de colar. Depois dela, o destino recebeu o texto revisado sem Enter, e a origem continuou com sua entrada intacta.
- A remoção do caminho de destino entre a descoberta e o clique exibiu erro no seletor e manteve o terminal anterior disponível. Na reabertura, a tarefa restaurou os dois terminais, o destino selecionado e nenhum processo em execução.
- Os testes Rust cobrem a leitura de metadados antigos, a preservação da mesma aba, a serialização do histórico de terminais e os bytes da colagem em CLIs com e sem suporte a colagem delimitada.

[Terminais reais de Claude Code e Codex na mesma tarefa](terminais-da-tarefa.png) · [Medições da build 0.3.0 e cargas utilizadas](medicoes-0.3.0.json).
